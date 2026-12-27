use crate::common::{World, check_invariants};
use ardia_state::actions::Action;
use ardia_state::model::Orientation;
use ardia_state::splits::SplitSide;
use ardia_state::{TabId, WindowId};

const PAGES: [&str; 4] = ["one", "two", "three", "last"];

#[derive(Clone, Copy, Debug)]
enum Start {
    Menu,
    Drop,
    Together,
}

#[derive(Clone, Copy, Debug)]
enum End {
    Unsplit,
    TakeOut,
    CloseOther,
}

#[derive(Clone, Copy, Debug)]
struct Case {
    pinned: bool,
    page: &'static str,
    start: Start,
    show_neighbour: bool,
    end: End,
}

struct Scene {
    w: World,
    windows: [WindowId; 2],
}

type Row = (String, Option<String>, bool);

impl Scene {
    fn new(pinned: bool, pages_here: bool) -> Scene {
        let mut w = World::new();
        let windows = [w.open(), w.open()];
        w.set_setting("shareTabsAcrossWindows", true);
        let tabs = PAGES.map(|page| w.open_tab(&windows[0], &format!("https://{page}.example/")));
        w.act(Action::GroupTabs {
            tabs: tabs[..3].to_vec(),
            name: "Folder".into(),
            pinned,
        });
        let mut scene = Scene { w, windows };
        for page in PAGES {
            scene.show(page, if pages_here { 1 } else { 0 });
        }
        scene
    }

    fn tab(&self, page: &str) -> TabId {
        self.tab_in(page, 1)
    }

    fn tab_in(&self, page: &str, window: usize) -> TabId {
        let s = &self.w.state;
        let url = format!("https://{page}.example/");
        let mut listed = s.windows[&self.windows[window]].tab_ids.iter();
        let found = listed.find(|t| s.tabs[*t].url == url);
        found.unwrap_or_else(|| panic!("{page} is listed")).clone()
    }

    fn show(&mut self, page: &str, window: usize) {
        let tab = self.tab_in(page, window);
        self.w.act(Action::ActivateTab { tab });
    }

    fn rows(&self, window: usize) -> Vec<Row> {
        let s = &self.w.state;
        let listed = s.windows[&self.windows[window]].tab_ids.iter();
        let row = |t: &TabId| {
            let folder = s.group_of(t.as_str());
            let name = folder.map(|g| g.name.clone());
            (
                s.tabs[t].url.clone(),
                name,
                folder.is_some_and(|g| g.pinned),
            )
        };
        listed.map(row).collect()
    }

    fn split_and_end(&mut self, case: Case) {
        if matches!(case.start, Start::Menu) {
            self.show("last", 1);
        }
        let (tab, anchor) = (self.tab(case.page), self.tab("last"));
        self.w.act(match case.start {
            Start::Menu => Action::SplitBeside {
                tab,
                side: SplitSide::Right,
            },
            Start::Drop => Action::DropIntoSplit {
                tab,
                anchor,
                side: SplitSide::Left,
            },
            Start::Together => Action::SplitTabs {
                tabs: vec![anchor, tab],
                orientation: Orientation::Horizontal,
            },
        });
        self.show(case.page, 1);
        check_invariants(&self.w.state);
        if case.show_neighbour {
            self.show(if case.page == "two" { "one" } else { "two" }, 1);
            check_invariants(&self.w.state);
        }
        let tab = self.tab(case.page);
        let split = self.w.state.split_of(tab.as_str()).expect("a split");
        let mut panes = split.tab_ids().into_iter();
        let other = panes.find(|pane| *pane != tab).expect("another pane");
        let split = split.id.clone();
        self.w.act(match case.end {
            End::Unsplit => Action::Unsplit { split },
            End::TakeOut => Action::RemoveFromSplit { tab },
            End::CloseOther => Action::CloseTabs {
                tabs: vec![other],
                last_closes_window: false,
            },
        });
        check_invariants(&self.w.state);
    }
}

fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for pinned in [false, true] {
        for page in &PAGES[..3] {
            for start in [Start::Menu, Start::Drop, Start::Together] {
                for show_neighbour in [false, true] {
                    for end in [End::Unsplit, End::TakeOut, End::CloseOther] {
                        cases.push(Case {
                            pinned,
                            page,
                            start,
                            show_neighbour,
                            end,
                        });
                    }
                }
            }
        }
    }
    cases
}

#[test]
fn a_tab_returns_from_its_split_wherever_its_page_was_open() {
    let mut wrong = Vec::new();
    for case in cases() {
        let [mut near, mut far] = [true, false].map(|here| Scene::new(case.pinned, here));
        near.split_and_end(case);
        far.split_and_end(case);
        for window in [1, 0] {
            let [mut now, mut expected] = [&far, &near].map(|scene| scene.rows(window));
            let in_folder = |page: &&str| {
                let url = format!("https://{page}.example/");
                expected.contains(&(url, Some("Folder".into()), case.pinned))
            };
            assert!(PAGES[..3].iter().all(in_folder), "{case:?}: {expected:?}");
            if case.pinned {
                now.retain(|(_, folder, _)| folder.is_some());
                expected.retain(|(_, folder, _)| folder.is_some());
            }
            if now != expected {
                wrong.push(format!(
                    "{case:?}, window {window}: {now:?} instead of {expected:?}"
                ));
            }
        }
    }
    let pinned = wrong.iter().filter(|case| case.contains("pinned: true"));
    let pinned = pinned.count();
    assert!(
        wrong.is_empty(),
        "{} wrong, {pinned} of them pinned: {wrong:#?}",
        wrong.len()
    );
}
