use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, NewTab};
use ardia_state::groups::ancestors;
use ardia_state::splits::SplitSide;
use ardia_state::{GroupId, TabId, WindowId};
use std::collections::BTreeSet;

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
