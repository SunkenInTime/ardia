use crate::bookmarks::BookmarkTree;
use crate::history::{History, HistoryMap};
use crate::ids::IdGen;
use std::collections::HashSet;

fn orders<T>(steps: &mut [T], start: usize, check: &impl Fn(&[T])) {
    if start == steps.len() {
        check(steps);
        return;
    }
    for next in start..steps.len() {
        steps.swap(start, next);
        orders(steps, start + 1, check);
        steps.swap(start, next);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Edit {
    Create,
    Rename,
    Reorder,
    Move,
    Delete,
    Undo,
}

#[test]
fn undo_keeps_each_moved_subtree_under_one_parent() {
    use Edit::*;
    orders(
        &mut [Delete, Move, Undo, Create, Rename, Reorder],
        0,
        &|steps| {
            if steps.iter().find(|s| matches!(s, Delete | Undo)) != Some(&Delete) {
                return;
            }
            let ids = IdGen::with_launch("order");
            let mut tree = BookmarkTree::new("", 1);
            let bar = tree.bar();
            let other = tree.other();
            let folder = tree.add_folder(&ids, &bar, None, "Folder", 1).unwrap();
            let peer = tree.add_folder(&ids, &bar, None, "Peer", 1).unwrap();
            let child = tree.add_folder(&ids, &other, None, "Child", 1).unwrap();
            let link = tree
                .add_url(&ids, &child, None, "Link", "https://a.test/", 1)
                .unwrap();
            let at_other = tree.removal_of(std::slice::from_ref(&child));
            let kept = tree
                .add_url(&ids, &folder, None, "Kept", "https://kept.test/", 1)
                .unwrap();
            tree.move_node(child.as_str(), &folder, None).unwrap();
            let mut expected = vec![folder.clone(), peer.clone()];
            let mut deleted = None;
            let mut moved = false;
            let mut name = "Peer";
            for step in steps {
                match step {
                    Create => {
                        let new = tree.add_folder(&ids, &bar, Some(0), "New", 2).unwrap();
                        expected.insert(0, new);
                    }
                    Rename => {
                        name = "Renamed";
                        tree.rename(peer.as_str(), name).unwrap();
                    }
                    Reorder => {
                        tree.move_many(std::slice::from_ref(&peer), &bar, Some(0))
                            .unwrap();
                        expected.retain(|id| id != &peer);
                        expected.insert(0, peer.clone());
                    }
                    Move => {
                        if deleted.is_some() {
                            assert_eq!(tree.restore_removed(&at_other), 2);
                        } else {
                            tree.move_node(child.as_str(), &other, None).unwrap();
                        }
                        moved = true;
                    }
                    Delete => {
                        let at = expected.iter().position(|id| id == &folder).unwrap();
                        expected.remove(at);
                        let selection = std::slice::from_ref(&folder);
                        deleted = Some((at, tree.removal_of(selection)));
                        tree.remove_many(selection);
                    }
                    Undo => {
                        let (at, snapshot) = deleted.take().unwrap();
                        expected.insert(at, folder.clone());
                        tree.restore_removed(&snapshot);
                    }
                }
                assert_eq!(tree.children(bar.as_str()), expected, "{steps:?}");
                assert_eq!(tree.get(peer.as_str()).unwrap().title(), name);
                let visible = moved || deleted.is_none();
                assert_eq!(tree.get(kept.as_str()).is_some(), deleted.is_none());
                assert_eq!(
                    tree.len(),
                    2 + expected.len() + 2 * usize::from(visible) + usize::from(deleted.is_none())
                );
                assert_eq!(tree.get(link.as_str()).is_some(), visible);
                let parent = if moved { &other } else { &folder };
                assert_eq!(tree.children(parent.as_str()).contains(&child), visible);
                let mut reached = HashSet::new();
                let mut stack = vec![&bar, &other];
                while let Some(id) = stack.pop() {
                    assert!(reached.insert(id), "{steps:?} {step:?}");
                    for next in tree.children(id.as_str()) {
                        assert_eq!(
                            tree.get(next.as_str()).unwrap().parent(),
                            Some(id),
                            "{steps:?} {step:?}"
                        );
                        stack.push(next);
                    }
                }
                assert_eq!(tree.len(), reached.len());
            }
            tree.remove(folder.as_str()).unwrap();
            assert_eq!(tree.children(child.as_str()), [link]);
        },
    );
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Visit(i64),
    Recall,
    Clear,
    Delete,
}

#[test]
fn range_clears_keep_other_visits_across_recall() {
    use Event::*;
    const PAGE: &str = "https://a.test/";
    const ALIAS: &str = "https://a.test/#section";
    const ROUTE: &str = "https://a.test/#/other";
    for cached in [false, true] {
        orders(
            &mut [Visit(10), Visit(20), Recall, Clear, Visit(30), Delete],
            0,
            &|steps| {
                let mut map = HistoryMap::default();
                let mut visits = Vec::new();
                let mut settled = false;
                map.edit(String::new(), |h| h.record_visit(ROUTE, "", None, 1));
                for &step in steps {
                    match step {
                        Visit(at) => {
                            let url = if at == 20 { ALIAS } else { PAGE };
                            map.edit(String::new(), |h| h.record_visit(url, "", None, at));
                            visits.push(at);
                        }
                        Recall => {
                            let mut history = History::default();
                            if cached {
                                history.record_visit(PAGE, "", None, 5);
                                let mut row = history.get(PAGE).unwrap().clone();
                                row.visit_times.clear();
                                history.upsert(row);
                                if !settled {
                                    visits.push(5);
                                }
                            }
                            map.recall("", history);
                            settled = true;
                        }
                        Clear => {
                            map.forget(String::new(), |h| h.remove_between(20, 31));
                            visits.retain(|&at| !(20..31).contains(&at));
                            settled = true;
                        }
                        Delete => {
                            map.forget(String::new(), |h| h.remove(ALIAS));
                            visits.clear();
                            settled = true;
                        }
                    }
                    let shown = map.suggested("").unwrap();
                    assert_eq!(
                        shown.len(),
                        1 + usize::from(!visits.is_empty()),
                        "{steps:?} {step:?} cached={cached}"
                    );
                    assert!(shown.get(ROUTE).is_some());
                    let entry = shown.get(PAGE);
                    assert_eq!(
                        entry.map(|e| e.last_visit),
                        visits.iter().copied().max(),
                        "{steps:?} {step:?} cached={cached}"
                    );
                    assert_eq!(
                        entry.map_or(0, |e| e.visits as usize),
                        visits.len(),
                        "{steps:?} {step:?} cached={cached}"
                    );
                    if let Some(entry) = entry {
                        let mut known = entry.visit_times.clone();
                        if known.is_empty() {
                            known.push(entry.last_visit);
                        }
                        known.sort_unstable();
                        visits.sort_unstable();
                        assert_eq!(known, visits, "{steps:?} {step:?} cached={cached}");
                    }
                    assert_eq!(map.settled("").is_some(), settled);
                }
            },
        );
    }
}

#[test]
fn recall_preserves_the_earliest_visit_past_the_timestamp_limit() {
    use crate::history::MAX_VISIT_TIMES;
    let mut map = HistoryMap::default();
    let url = "https://many.test/";
    map.edit(String::new(), |history| {
        history.record_visit(url, "", None, 1);
        for _ in 0..MAX_VISIT_TIMES {
            history.record_visit(url, "", None, 2);
        }
    });
    map.recall("", History::default());
    assert_eq!(map.suggested(""), map.get(""));
    map.forget(String::new(), |h| h.remove_between(2, 3));
    let row = map.settled("").unwrap().get(url).unwrap();
    assert_eq!((row.visits, row.last_visit), (1, 1));
}
