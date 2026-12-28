use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, GroupPatch, NewTab, PageUpdate};
use ardia_state::groups::{GroupColor, ancestors};
use ardia_state::model::restore_id;
use ardia_state::splits::SplitSide;
use ardia_state::{GroupId, TabId, WindowId};
use std::collections::BTreeSet;
use std::sync::Arc;

const OUTER: &str = "Outer";
const INNER: &str = "Inner";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    Menu,
    EveryTab,
}

#[derive(Clone, Copy, Debug)]
struct Case {
    nested: bool,
    moved: &'static str,
    from: usize,
    how: How,
}

struct Scene {
    w: World,
    windows: [WindowId; 2],
}

type Row = (String, Vec<String>);

impl Scene {
    fn new(nested: bool, blank: Option<usize>) -> Scene {
        let mut w = World::new();
        let windows = [w.open(), w.open()];
        w.set_setting("shareTabsAcrossWindows", true);
        let mut scene = Scene { w, windows };
        let outer = scene.folder(OUTER, &["one", "two"], blank);
        if nested {
            let inner = scene.folder(INNER, &["three", "four"], blank);
            scene.w.act(Action::MoveGroup {
                group: inner,
                before: None,
                pinned: false,
                parent: Some(outer),
            });
        }
        let first = scene.windows[0].clone();
        scene.w.open_tab(&first, "https://last.example/");
        for window in [0, 1] {
            scene.named(OUTER, window);
        }
        scene
    }

    fn folder(&mut self, name: &str, pages: &[&str], blank: Option<usize>) -> GroupId {
        let window = self.windows[0].clone();
        let mut tabs: Vec<TabId> = Vec::new();
        for (at, page) in pages.iter().enumerate() {
            if blank == Some(at) {
                tabs.push(self.new_tab());
            }
            let url = format!("https://{page}.example/");
            tabs.push(self.w.open_tab(&window, &url));
        }
        if blank == Some(pages.len()) {
            tabs.push(self.new_tab());
        }
        let made = self.w.act(Action::GroupTabs {
            tabs,
            name: name.into(),
            pinned: false,
        });
        made.group.expect("a folder")
    }

    fn new_tab(&mut self) -> TabId {
        let made = self.w.act(Action::NewTab {
            window: self.windows[0].clone(),
            tab: NewTab::default(),
        });
        made.tab.expect("a New Tab page")
    }

    fn named(&self, name: &str, window: usize) -> GroupId {
        let mut groups = self.w.state.groups.values();
        let found = groups.find(|g| g.name == name && g.window_id == self.windows[window]);
        found.expect("the folder is there").id.clone()
    }

    fn blanks_in_folders(&self) -> usize {
        let s = &self.w.state;
        let blank = |t: &&TabId| s.tabs[*t].url.is_empty() && s.group_of(t.as_str()).is_some();
        s.tabs.keys().filter(blank).count()
    }

    fn homes_of_blanks(&self) -> Vec<Vec<String>> {
        let s = &self.w.state;
        let blanks = s.tabs.values().filter(|t| t.url.is_empty());
        let mut homes: Vec<Vec<String>> = blanks
            .filter_map(|t| s.group_of(t.id.as_str()))
            .map(|g| {
                let above = ancestors(&s.groups, g.id.as_str());
                let path = std::iter::once(g.id.clone()).chain(above);
                path.map(|id| s.groups[&id].name.clone()).collect()
            })
            .collect();
        homes.sort();
        homes
    }

    fn rows(&self, window: usize) -> Vec<Row> {
        let s = &self.w.state;
        let listed = s.windows[&self.windows[window]].tab_ids.iter();
        let pages = listed.filter(|t| !s.tabs[*t].url.is_empty());
        pages
            .map(|t| {
                let folder = s.group_of(t.as_str()).map(|g| g.id.clone());
                let path = folder.iter().flat_map(|id| {
                    let above = ancestors(&s.groups, id.as_str());
                    std::iter::once(id.clone()).chain(above)
                });
                let names = path.map(|id| s.groups[&id].name.clone()).collect();
                (s.tabs[t].url.clone(), names)
            })
            .collect()
    }

    fn move_folder(&mut self, case: Case) {
        let group = self.named(case.moved, case.from);
        let window = self.windows[1 - case.from].clone();
        let tabs = self.w.state.groups[&group].tab_ids.clone();
        self.w.act(match case.how {
            How::Menu => Action::MoveGroupToWindow { group, window },
            How::EveryTab => Action::MoveTabs {
                tabs,
                window,
                before: None,
            },
        });
    }

    fn folders_listed_twice(&self) -> Vec<String> {
        let mut seen = BTreeSet::new();
        let groups = self.w.state.groups.values();
        let twice = groups.filter(|g| !seen.insert((g.window_id.to_string(), g.name.clone())));
        twice
            .map(|g| format!("{} in {}", g.name, g.window_id))
            .collect()
    }
}

#[test]
fn a_folder_with_a_new_tab_page_joins_its_copy_in_the_window_it_moves_to() {
    let mut wrong = Vec::new();
    let mut cases = Vec::new();
    for how in [How::Menu, How::EveryTab] {
        for from in [0, 1] {
            for (nested, moved) in [(false, OUTER), (true, OUTER), (true, INNER)] {
                cases.push(Case {
                    nested,
                    moved,
                    from,
                    how,
                });
            }
        }
    }
    for case in cases {
        let mut plain = Scene::new(case.nested, None);
        plain.move_folder(case);
        assert!(plain.folders_listed_twice().is_empty(), "{case:?}");
        for blank in 0..=2 {
            let mut scene = Scene::new(case.nested, Some(blank));
            let blanks = scene.blanks_in_folders();
            assert_eq!(blanks, 1 + usize::from(case.nested));
            scene.move_folder(case);
            let twice = scene.folders_listed_twice();
            if !twice.is_empty() {
                wrong.push(format!(
                    "{case:?}, New Tab page at {blank}: {twice:?} twice"
                ));
                continue;
            }
            check_invariants(&scene.w.state);
            for window in [0, 1] {
                let (now, expected) = (scene.rows(window), plain.rows(window));
                if now != expected {
                    wrong.push(format!(
                        "{case:?}, New Tab page at {blank}, window {window}: {now:?} instead of {expected:?}"
                    ));
                }
            }
            if scene.blanks_in_folders() != blanks {
                wrong.push(format!(
                    "{case:?}, New Tab page at {blank}: it left its folder"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

fn page(scene: &Scene, name: &str, window: usize) -> TabId {
    let s = &scene.w.state;
    let url = format!("https://{name}.example/");
    let mut listed = s.windows[&scene.windows[window]].tab_ids.iter();
    let found = listed.find(|t| s.tabs[*t].url == url);
    found.expect("the page is listed").clone()
}

fn joined_in_the_second_window(scene: &mut Scene) {
    let blank = scene.new_tab();
    let group = scene.named(OUTER, 0);
    scene.w.act(Action::AddToGroup {
        group,
        tabs: vec![blank],
    });
    let copy = scene.named(OUTER, 1);
    scene.move_folder(Case {
        nested: false,
        moved: OUTER,
        from: 0,
        how: How::Menu,
    });
    assert!(!scene.w.state.groups.contains_key(&copy), "the copy joined");
}

fn is_back_in(scene: &Scene, name: &str, folders: &[&str]) {
    check_invariants(&scene.w.state);
    let twice = scene.folders_listed_twice();
    assert!(twice.is_empty(), "{twice:?} twice");
    let url = format!("https://{name}.example/");
    let rows = scene.rows(1);
    let row = rows.iter().find(|(listed, _)| *listed == url);
    assert_eq!(row.expect("the page is back").1, folders, "{rows:?}");
}

#[test]
fn a_nested_folder_closed_in_the_copy_comes_back_inside_the_joined_folder() {
    let mut scene = Scene::new(true, None);
    let group = scene.named(INNER, 1);
    scene.w.act(Action::CloseGroup { group });
    joined_in_the_second_window(&mut scene);
    scene.w.act(Action::ReopenClosed { window: None });
    is_back_in(&scene, "three", &[INNER, OUTER]);
    is_back_in(&scene, "four", &[INNER, OUTER]);
}

#[test]
fn a_tab_closed_in_the_copy_comes_back_in_the_joined_folder() {
    let mut scene = Scene::new(false, None);
    let two = page(&scene, "two", 1);
    scene.w.act(Action::CloseTabs {
        tabs: vec![two],
        last_closes_window: false,
    });
    joined_in_the_second_window(&mut scene);
    let window = Some(scene.windows[1].clone());
    scene.w.act(Action::ReopenClosed { window });
    is_back_in(&scene, "two", &[OUTER]);
}

#[test]
fn a_tab_split_out_of_the_copy_goes_back_to_the_joined_folder() {
    let mut scene = Scene::new(false, None);
    let two = page(&scene, "two", 1);
    scene.w.act(Action::ActivateTab { tab: two });
    let (tab, anchor) = (page(&scene, "two", 1), page(&scene, "last", 1));
    scene.w.act(Action::DropIntoSplit {
        tab,
        anchor,
        side: SplitSide::Left,
    });
    joined_in_the_second_window(&mut scene);
    let mut splits = scene.w.state.splits.keys();
    let split = splits.next().expect("the split is still there").clone();
    scene.w.act(Action::Unsplit { split });
    is_back_in(&scene, "two", &[OUTER]);
}

#[derive(Clone, Copy, Debug)]
enum Closed {
    EachPage,
    PagesTogether,
    WholeFolder,
}

impl Scene {
    fn keep_a_new_tab_page_in(&mut self, folder: &str, window: usize) {
        let made = self.w.act(Action::NewTab {
            window: self.windows[window].clone(),
            tab: NewTab::default(),
        });
        let group = self.named(folder, window);
        self.w.act(Action::AddToGroup {
            group,
            tabs: vec![made.tab.expect("a New Tab page")],
        });
    }

    fn close_and_reopen(&mut self, closed: Closed, from: usize) {
        let folder = self.named(OUTER, from);
        let s = &self.w.state;
        let mut pages = s.groups[&folder].tab_ids.clone();
        pages.retain(|t| !s.tabs[t].url.is_empty());
        let close = |tabs| Action::CloseTabs {
            tabs,
            last_closes_window: false,
        };
        match closed {
            Closed::EachPage => {
                for page in pages {
                    self.w.act(close(vec![page]));
                }
            }
            Closed::PagesTogether => {
                self.w.act(close(pages));
            }
            Closed::WholeFolder => {
                self.w.act(Action::CloseGroup { group: folder });
            }
        }
        check_invariants(&self.w.state);
        while !(self.w.state.closed.tabs.is_empty() && self.w.state.closed.groups.is_empty()) {
            self.w.act(Action::ReopenClosed { window: None });
            check_invariants(&self.w.state);
        }
    }
}

#[test]
fn reopened_pages_go_back_to_the_folder_a_window_still_has() {
    let mut wrong = Vec::new();
    for (nested, blank_in_folder) in [(false, OUTER), (true, OUTER), (true, INNER)] {
        for closed in [Closed::EachPage, Closed::PagesTogether, Closed::WholeFolder] {
            for from in [0, 1] {
                let mut plain = Scene::new(nested, None);
                plain.close_and_reopen(closed, from);
                for blank_in in [0, 1] {
                    let case = format!(
                        "nested {nested}, {closed:?} from window {from}, New Tab page in {blank_in_folder} of {blank_in}"
                    );
                    let mut scene = Scene::new(nested, None);
                    scene.keep_a_new_tab_page_in(blank_in_folder, blank_in);
                    let homes = |scene: &Scene| {
                        let mut homes = scene.homes_of_blanks();
                        if !matches!(closed, Closed::WholeFolder) {
                            homes.iter_mut().for_each(|path| path.truncate(1));
                        }
                        homes
                    };
                    let blanks = homes(&scene);
                    scene.close_and_reopen(closed, from);
                    if homes(&scene) != blanks {
                        wrong.push(format!("{case}: the New Tab page left its folder"));
                    }
                    let twice = scene.folders_listed_twice();
                    if !twice.is_empty() {
                        wrong.push(format!("{case}: {twice:?} twice"));
                        continue;
                    }
                    for window in [0, 1] {
                        let listed = |scene: &Scene| -> Vec<Row> {
                            let mut rows = scene.rows(window);
                            if !matches!(closed, Closed::WholeFolder) {
                                rows.iter_mut().for_each(|(_, path)| path.truncate(1));
                            }
                            rows.sort();
                            rows
                        };
                        let (now, expected) = (listed(&scene), listed(&plain));
                        if now != expected {
                            wrong.push(format!(
                                "{case}, window {window}: {now:?} instead of {expected:?}"
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

#[test]
fn a_tab_leaves_its_split_for_the_folder_another_window_still_has() {
    for split_in in [0, 1] {
        let mut scene = Scene::new(false, None);
        scene.keep_a_new_tab_page_in(OUTER, 1 - split_in);
        for name in ["two", "one"] {
            let tab = page(&scene, name, split_in);
            scene.w.act(Action::ActivateTab { tab });
            let (tab, anchor) = (page(&scene, name, split_in), page(&scene, "last", split_in));
            scene.w.act(Action::DropIntoSplit {
                tab,
                anchor,
                side: SplitSide::Left,
            });
        }
        let mut splits = scene.w.state.splits.keys();
        let split = splits.next().expect("a split").clone();
        scene.w.act(Action::Unsplit { split });
        check_invariants(&scene.w.state);
        let twice = scene.folders_listed_twice();
        assert!(twice.is_empty(), "split in {split_in}: {twice:?} twice");
        for name in ["one", "two"] {
            let folder = scene
                .w
                .state
                .group_of(page(&scene, name, split_in).as_str());
            assert_eq!(folder.map(|g| g.name.as_str()), Some(OUTER), "{name}");
        }
    }
}

#[test]
fn a_page_that_left_before_its_folder_was_joined_still_finds_the_other_copy() {
    for in_split in [false, true] {
        let mut scene = Scene::new(false, None);
        let two = page(&scene, "two", 0);
        if in_split {
            scene.w.act(Action::ActivateTab { tab: two });
            let (tab, anchor) = (page(&scene, "two", 0), page(&scene, "last", 0));
            scene.w.act(Action::DropIntoSplit {
                tab,
                anchor,
                side: SplitSide::Left,
            });
        } else {
            scene.w.act(Action::CloseTabs {
                tabs: vec![two],
                last_closes_window: false,
            });
        }
        let left = scene.named(OUTER, 0);
        scene.move_folder(Case {
            nested: false,
            moved: OUTER,
            from: 1,
            how: How::Menu,
        });
        assert!(!scene.w.state.groups.contains_key(&left), "the copy joined");
        scene.keep_a_new_tab_page_in(OUTER, 1);
        let one = page(&scene, "one", 0);
        scene.w.act(Action::CloseTabs {
            tabs: vec![one],
            last_closes_window: false,
        });
        let action = if in_split {
            let mut splits = scene.w.state.splits.keys();
            let split = splits.next().expect("a split").clone();
            Action::Unsplit { split }
        } else {
            let mut closed = scene.w.state.closed.tabs.iter();
            let entry = closed.find(|c| c.tab.url == "https://two.example/");
            Action::RestoreClosed {
                id: entry.expect("the closed page").id.clone(),
                window: Some(scene.windows[0].clone()),
            }
        };
        scene.w.act(action);
        check_invariants(&scene.w.state);
        let twice = scene.folders_listed_twice();
        assert!(twice.is_empty(), "split {in_split}: {twice:?} twice");
        let two = page(&scene, "two", 0);
        let folder = scene.w.state.group_of(two.as_str());
        assert_eq!(folder.map(|g| g.name.as_str()), Some(OUTER));
    }
}

#[test]
fn a_folder_reopened_among_pins_leaves_the_open_one_alone() {
    for from in [0, 1] {
        let other = 1 - from;
        let mut scene = Scene::new(true, None);
        scene.keep_a_new_tab_page_in(INNER, other);
        let four = page(&scene, "four", from);
        scene.w.act(Action::CloseTabs {
            tabs: vec![four],
            last_closes_window: false,
        });
        let group = scene.named(INNER, from);
        scene.w.act(Action::CloseGroup { group });
        let open = scene.named(INNER, other);
        scene.w.act(Action::MoveGroup {
            group: open.clone(),
            before: None,
            pinned: false,
            parent: None,
        });
        let group = scene.named(OUTER, from);
        scene.w.act(Action::UpdateGroup {
            group,
            patch: GroupPatch {
                pinned: Some(true),
                ..GroupPatch::default()
            },
        });
        let before = scene.w.state.groups[&open].clone();
        assert!(!before.pinned && before.parent_id.is_none());
        for _ in ["three", "four"] {
            scene.w.act(Action::ReopenClosed { window: None });
            check_invariants(&scene.w.state);
        }
        let s = &scene.w.state;
        let [three, four] = ["three", "four"].map(|name| {
            let tab = page(&scene, name, from);
            s.group_of(tab.as_str()).expect("a folder")
        });
        assert!(three.pinned && three.name == INNER, "closed in {from}");
        assert_eq!(three.id, four.id, "closed in {from}");
        let left = s.groups.get(&open);
        let left = left.map(|g| (g.pinned, g.tab_ids.clone()));
        assert_eq!(
            left,
            Some((false, before.tab_ids.clone())),
            "closed in {from}"
        );
    }
}

fn update(scene: &mut Scene, group: GroupId, patch: GroupPatch) {
    scene.w.act(Action::UpdateGroup { group, patch });
}

fn split_off(scene: &mut Scene, name: &str, window: usize) {
    let tab = page(scene, name, window);
    scene.w.act(Action::ActivateTab { tab });
    let (tab, anchor) = (page(scene, name, window), page(scene, "last", window));
    scene.w.act(Action::DropIntoSplit {
        tab,
        anchor,
        side: SplitSide::Left,
    });
}

fn end_the_split(scene: &mut Scene) {
    let mut splits = scene.w.state.splits.keys();
    let split = splits.next().expect("a split").clone();
    scene.w.act(Action::Unsplit { split });
    check_invariants(&scene.w.state);
}

#[test]
fn a_folder_keeps_the_name_and_color_it_got_while_its_pages_were_away() {
    for from in [0, 1] {
        for in_split in [false, true] {
            let mut scene = Scene::new(false, None);
            scene.keep_a_new_tab_page_in(OUTER, 1 - from);
            for name in ["one", "two"] {
                if in_split {
                    split_off(&mut scene, name, from);
                } else {
                    let tabs = vec![page(&scene, name, from)];
                    scene.w.act(Action::CloseTabs {
                        tabs,
                        last_closes_window: false,
                    });
                }
            }
            let group = scene.named(OUTER, 1 - from);
            let renamed = GroupPatch {
                name: Some("Renamed".into()),
                icon: Some(Some("star".into())),
                color: Some(Some(GroupColor::Red)),
                ..GroupPatch::default()
            };
            update(&mut scene, group, renamed);
            if in_split {
                end_the_split(&mut scene);
            } else {
                for _ in ["two", "one"] {
                    scene.w.act(Action::ReopenClosed { window: None });
                    check_invariants(&scene.w.state);
                }
            }
            let folders = scene.w.state.groups.values();
            let looks: Vec<_> = folders
                .map(|g| (g.name.as_str(), g.icon.as_deref(), g.color))
                .collect();
            let renamed = ("Renamed", Some("star"), Some(GroupColor::Red));
            assert_eq!(looks, [renamed; 2], "from {from}, split {in_split}");
        }
    }
}

#[test]
fn a_folder_made_again_among_pins_after_a_split_leaves_the_open_one_alone() {
    for from in [0, 1] {
        let other = 1 - from;
        let mut scene = Scene::new(true, None);
        scene.keep_a_new_tab_page_in(INNER, other);
        let four = page(&scene, "four", from);
        scene.w.act(Action::CloseTabs {
            tabs: vec![four],
            last_closes_window: false,
        });
        split_off(&mut scene, "three", from);
        let open = scene.named(INNER, other);
        scene.w.act(Action::MoveGroup {
            group: open.clone(),
            before: None,
            pinned: false,
            parent: None,
        });
        let outer = scene.named(OUTER, from);
        let pinned = GroupPatch {
            pinned: Some(true),
            ..GroupPatch::default()
        };
        update(&mut scene, outer, pinned);
        let before = scene.w.state.groups[&open].tab_ids.clone();
        end_the_split(&mut scene);
        let three = page(&scene, "three", from);
        let s = &scene.w.state;
        let back = s.group_of(three.as_str()).expect("a folder");
        assert!(back.pinned && back.name == INNER, "split in {from}");
        let left = s.groups.get(&open).map(|g| (g.pinned, g.tab_ids.clone()));
        assert_eq!(left, Some((false, before)), "split in {from}");
    }
}

#[test]
fn a_folder_that_joins_its_copy_keeps_the_copys_engine_group() {
    let mut scene = Scene::new(false, None);
    let group = scene.named(OUTER, 0);
    let known = GroupPatch {
        chromium_group_id: Some("engine-group".into()),
        ..GroupPatch::default()
    };
    update(&mut scene, group, known);
    scene.move_folder(Case {
        nested: false,
        moved: OUTER,
        from: 1,
        how: How::Menu,
    });
    let joined = &scene.w.state.groups[&scene.named(OUTER, 0)];
    assert_eq!(joined.chromium_group_id(), Some("engine-group"));
}

#[test]
fn a_folder_that_joins_an_open_copy_takes_the_open_ones_engine_group() {
    let mut scene = Scene::new(false, None);
    for (window, token) in [(0, "open"), (1, "arriving")] {
        let group = scene.named(OUTER, window);
        let known = GroupPatch {
            chromium_group_id: Some(token.into()),
            ..GroupPatch::default()
        };
        update(&mut scene, group, known);
    }
    scene.move_folder(Case {
        nested: false,
        moved: OUTER,
        from: 1,
        how: How::Menu,
    });
    let joined = &scene.w.state.groups[&scene.named(OUTER, 0)];
    assert_eq!(joined.chromium_group_id(), Some("open"));
}

#[test]
fn a_new_name_reaches_every_window_that_still_has_the_folder() {
    for renamed_in in [0, 2] {
        let mut scene = Scene::new(false, None);
        let third = scene.w.open();
        let windows = [&scene.windows[0], &scene.windows[1], &third].map(WindowId::clone);
        let folder_in = |scene: &Scene, window: usize| {
            let mut groups = scene.w.state.groups.values();
            let found = groups.find(|g| g.window_id == windows[window]);
            found.expect("the folder is there").id.clone()
        };
        for window in [0, 2] {
            let made = scene.w.act(Action::NewTab {
                window: windows[window].clone(),
                tab: NewTab::default(),
            });
            let group = folder_in(&scene, window);
            scene.w.act(Action::AddToGroup {
                group,
                tabs: vec![made.tab.expect("a New Tab page")],
            });
        }
        for name in ["one", "two"] {
            let tabs = vec![page(&scene, name, 1)];
            scene.w.act(Action::CloseTabs {
                tabs,
                last_closes_window: false,
            });
        }
        let look = GroupPatch {
            name: Some("Renamed".into()),
            icon: Some(Some("star".into())),
            color: Some(Some(GroupColor::Red)),
            ..GroupPatch::default()
        };
        let group = folder_in(&scene, renamed_in);
        update(&mut scene, group, look);
        for open_in in [2, 3, 3] {
            let folders = scene.w.state.groups.values();
            let looks: Vec<_> = folders
                .map(|g| (g.name.as_str(), g.icon.as_deref(), g.color))
                .collect();
            let renamed = ("Renamed", Some("star"), Some(GroupColor::Red));
            assert_eq!(looks, vec![renamed; open_in], "renamed in {renamed_in}");
            if !scene.w.state.closed.tabs.is_empty() {
                let window = Some(windows[1].clone());
                scene.w.act(Action::ReopenClosed { window });
                check_invariants(&scene.w.state);
            }
        }
    }
}

type Seen = (
    [Vec<Row>; 2],
    [Vec<(usize, Option<String>)>; 2],
    Vec<(WindowId, String, bool)>,
);

fn seen(scene: &Scene) -> Seen {
    let rows = [0, 1].map(|window| scene.rows(window));
    let groups = scene.w.state.groups.values();
    let mut folders: Vec<_> = groups
        .map(|g| (g.window_id.clone(), g.name.clone(), g.pinned))
        .collect();
    folders.sort();
    let blanks = [0, 1].map(|window| {
        let s = &scene.w.state;
        let listed = s.windows[&scene.windows[window]].tab_ids.iter().enumerate();
        let blanks = listed.filter(|(_, t)| s.tabs[*t].url.is_empty());
        let home = |t: &TabId| s.group_of(t.as_str()).map(|g| g.name.clone());
        blanks.map(|(at, t)| (at, home(t))).collect()
    });
    (rows, blanks, folders)
}

fn pinned_scene(nested: bool, shown_in: usize) -> Scene {
    let mut scene = Scene::new(nested, None);
    let group = scene.named(OUTER, 0);
    let pinned = GroupPatch {
        pinned: Some(true),
        ..GroupPatch::default()
    };
    update(&mut scene, group, pinned);
    for name in ["one", "two", "three", "four", "last"] {
        if nested || !["three", "four"].contains(&name) {
            let tab = page(&scene, name, shown_in);
            scene.w.act(Action::ActivateTab { tab });
        }
    }
    scene
}

#[test]
fn a_pinned_folder_reopened_beside_what_was_left_of_it_is_there_once() {
    let mut wrong = Vec::new();
    for (nested, blank_in_folder) in [(false, OUTER), (true, OUTER), (true, INNER)] {
        for (from, shown_in) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            for blank_in in [None, Some(0), Some(1)] {
                let case = format!(
                    "nested {nested}, closed in {from}, pages in {shown_in}, New Tab page in {blank_in_folder} of {blank_in:?}"
                );
                let mut scene = pinned_scene(nested, shown_in);
                if let Some(window) = blank_in {
                    scene.keep_a_new_tab_page_in(blank_in_folder, window);
                }
                let before = seen(&scene);
                scene.close_and_reopen(Closed::WholeFolder, from);
                let after = seen(&scene);
                if after != before {
                    wrong.push(format!("{case}: {after:?} instead of {before:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

#[test]
fn a_page_that_moved_on_stays_beside_its_reopened_pinned_folder() {
    let mut scene = pinned_scene(false, 0);
    let group = scene.named(OUTER, 1);
    scene.w.act(Action::CloseGroup { group });
    let tab = page(&scene, "one", 0);
    scene.w.act(Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some("https://moved.example/".into()),
            ..PageUpdate::default()
        },
    });
    scene.w.act(Action::ReopenClosed { window: None });
    check_invariants(&scene.w.state);
    let twice = scene.folders_listed_twice();
    assert!(twice.is_empty(), "{twice:?} twice");
    for window in [0, 1] {
        let mut rows = scene.rows(window);
        rows.sort();
        let row = |name: &str, folder: &[&str]| {
            let folder = folder.iter().map(|name| (*name).to_owned()).collect();
            (format!("https://{name}.example/"), folder)
        };
        let expected = [
            row("last", &[]),
            row("moved", &[]),
            row("one", &[OUTER]),
            row("two", &[OUTER]),
        ];
        assert_eq!(rows, expected, "window {window}");
    }
    assert!(
        scene.w.state.tabs[&tab].page.has_page(),
        "the page stays open"
    );
}

fn go_to(scene: &mut Scene, tab: &TabId, url: &str) {
    scene.w.act(Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some(url.into()),
            ..PageUpdate::default()
        },
    });
}

#[test]
fn a_page_that_moved_to_another_pins_address_does_not_take_its_place() {
    let mut scene = pinned_scene(false, 0);
    let two = page(&scene, "two", 1);
    scene.w.act(Action::ActivateTab { tab: two });
    let last = page(&scene, "last", 1);
    scene.w.act(Action::ActivateTab { tab: last });
    let kept = page(&scene, "one", 0);
    let group = scene.named(OUTER, 1);
    scene.w.act(Action::CloseGroup { group });
    go_to(&mut scene, &kept, "https://two.example/");
    scene.w.act(Action::ReopenClosed { window: None });
    check_invariants(&scene.w.state);
    let twice = scene.folders_listed_twice();
    assert!(twice.is_empty(), "{twice:?} twice");
    let s = &scene.w.state;
    assert!(s.tabs[&kept].page.has_page(), "the page stays open");
    assert!(s.group_of(kept.as_str()).is_none(), "it isn't that pin");
    for window in [0, 1] {
        let mut rows = scene.rows(window);
        rows.sort();
        let names: Vec<_> = rows
            .iter()
            .map(|(url, path)| (&url[8..11], path.len()))
            .collect();
        assert_eq!(names, [("las", 0), ("one", 1), ("two", 0), ("two", 1)]);
    }
}

#[test]
fn a_page_goes_back_to_the_pin_in_its_own_container() {
    let mut w = World::new();
    let windows = [w.open(), w.open()];
    w.set_setting("shareTabsAcrossWindows", true);
    let tabs = [0, 1].map(|_| w.open_tab(&windows[0], "https://same.example/"));
    let last = w.open_tab(&windows[0], "https://last.example/");
    let profile = w.state.tabs[&tabs[0]].profile_id.clone();
    let work = w.state.profiles[&profile].containers[0].id.clone();
    w.act(Action::MoveTabToContainer {
        tab: tabs[1].clone(),
        container: Some(work.clone()),
    });
    let made = w.act(Action::GroupTabs {
        tabs: tabs.to_vec(),
        name: OUTER.into(),
        pinned: true,
    });
    let mut scene = Scene { w, windows };
    let folder = made.group.expect("a folder");
    let first = scene.w.state.groups[&folder].tab_ids[0].clone();
    let key = scene.w.state.tabs[&first].pin_key().to_owned();
    let other = scene.named(OUTER, 1);
    let mut copies = scene.w.state.groups[&other].tab_ids.iter();
    let copy = copies.find(|t| scene.w.state.tabs[*t].pin_key() == key);
    let copy = copy.expect("its copy").clone();
    scene.w.act(Action::ActivateTab { tab: copy });
    scene.w.act(Action::ActivateTab { tab: last });
    let kept = tabs[1].clone();
    assert!(scene.w.state.tabs[&kept].page.has_page());
    let group = scene.named(OUTER, 1);
    scene.w.act(Action::CloseGroup { group });
    scene.w.act(Action::ReopenClosed { window: None });
    check_invariants(&scene.w.state);
    let s = &scene.w.state;
    assert_eq!(s.tabs[&kept].container_id, Some(work.clone()));
    assert!(s.tabs[&kept].page.has_page(), "the page stays open");
    for window in [0, 1] {
        let folder = &s.groups[&scene.named(OUTER, window)];
        let containers = folder
            .tab_ids
            .iter()
            .map(|t| s.tabs[t].container_id.clone());
        assert!(folder.pinned);
        assert_eq!(containers.collect::<Vec<_>>(), [None, Some(work.clone())]);
    }
    assert!(s.groups[&scene.named(OUTER, 0)].tab_ids.contains(&kept));
}

#[test]
fn a_page_removed_from_history_does_not_shift_which_page_belongs_to_which_pin() {
    let mut scene = pinned_scene(false, 0);
    for name in ["two", "last"] {
        let tab = page(&scene, name, 1);
        scene.w.act(Action::ActivateTab { tab });
    }
    let kept = page(&scene, "one", 0);
    let profile = scene.w.state.tabs[&kept].profile_id.clone();
    let group = scene.named(OUTER, 1);
    scene.w.act(Action::CloseGroup { group });
    go_to(&mut scene, &kept, "https://two.example/");
    scene.w.act(Action::RemoveHistory {
        profile,
        url: "https://one.example/".into(),
    });
    assert_eq!(scene.w.state.closed.groups[0].tabs.len(), 1);
    scene.w.act(Action::ReopenClosed { window: None });
    check_invariants(&scene.w.state);
    let s = &scene.w.state;
    assert!(s.tabs[&kept].page.has_page(), "the page stays open");
    assert!(s.group_of(kept.as_str()).is_none(), "it isn't that pin");
    for window in [0, 1] {
        assert_eq!(s.groups[&scene.named(OUTER, window)].tab_ids.len(), 1);
    }
}

#[test]
fn a_sleeping_pin_with_its_own_history_comes_back_with_it() {
    let mut scene = pinned_scene(false, 0);
    let kept = page(&scene, "one", 0);
    let asleep = page(&scene, "one", 1);
    let own = TabId::new("its-own-history");
    let tabs = Arc::make_mut(&mut scene.w.state.tabs);
    let tab = tabs.get_mut(&asleep).expect("the other copy");
    assert!(!tab.page.has_page());
    Arc::make_mut(tab).page.wake = Some(restore_id(&own));
    let group = scene.named(OUTER, 1);
    scene.w.act(Action::CloseGroup { group });
    scene.w.act(Action::ReopenClosed { window: None });
    check_invariants(&scene.w.state);
    let s = &scene.w.state;
    assert!(s.tabs[&kept].page.has_page(), "the other page stays open");
    let folder = &s.groups[&scene.named(OUTER, 1)];
    let mut histories = folder.tab_ids.iter().map(|t| s.tabs[t].history_key());
    assert!(histories.any(|key| key == own), "its history is there");
    let twice = scene.folders_listed_twice();
    assert!(twice.is_empty(), "{twice:?} twice");
}

#[test]
fn reopening_a_pinned_folder_shows_its_page_and_names_the_tabs_that_stay() {
    for nested in [false, true] {
        for (from, shown_in) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let case = format!("nested {nested}, closed in {from}, pages in {shown_in}");
            let mut scene = pinned_scene(nested, shown_in);
            let group = scene.named(OUTER, from);
            scene.w.act(Action::CloseGroup { group });
            let made = scene.w.act(Action::ReopenClosed { window: None });
            check_invariants(&scene.w.state);
            let s = &scene.w.state;
            let mut reopened = made.reopened_tabs.iter();
            assert!(reopened.all(|(_, t)| s.tabs.contains_key(t)), "{case}");
            let shown = s.windows[&scene.windows[from]].active_tab();
            let shown = &s.tabs[shown.expect("a shown tab")];
            assert_eq!(shown.url, "https://one.example/", "{case}");
            let folder = s.group_of(shown.id.as_str()).expect("a folder");
            assert!(folder.pinned, "{case}");
            let copies = s.tabs.values().filter(|t| t.url == shown.url);
            let pages = copies.filter(|t| t.page.has_page()).count();
            assert_eq!(pages, usize::from(from != shown_in), "{case}");
            assert_eq!(shown.page.has_page(), from != shown_in, "{case}");
        }
    }
}

#[test]
fn a_subfolder_closed_from_what_was_left_comes_back_inside_the_pinned_folder() {
    let mut scene = pinned_scene(true, 0);
    let group = scene.named(OUTER, 1);
    scene.w.act(Action::CloseGroup { group });
    let group = scene.named(INNER, 0);
    scene.w.act(Action::CloseGroup { group });
    let entries = scene.w.state.closed.groups.iter();
    let outer = entries.rev().find(|g| g.group.name == OUTER);
    let id = outer.expect("the pinned folder").id.clone();
    scene.w.act(Action::RestoreClosed { id, window: None });
    scene.w.act(Action::ReopenClosed { window: None });
    check_invariants(&scene.w.state);
    assert!(scene.w.state.closed.groups.is_empty());
    let outer = scene.named(OUTER, 0);
    let s = &scene.w.state;
    let inner = s.groups.values().filter(|g| g.name == INNER);
    let inner = inner.filter(|g| g.window_id == scene.windows[0]);
    let parents: Vec<_> = inner.map(|g| g.parent_id.clone()).collect();
    assert!(!parents.is_empty());
    assert!(
        parents.iter().all(|p| *p == Some(outer.clone())),
        "{parents:?}"
    );
}
