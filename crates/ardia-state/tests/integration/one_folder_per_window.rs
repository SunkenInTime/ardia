use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, GroupPatch, NewTab, PageUpdate};
use ardia_state::groups::TabGroup;
use ardia_state::ids::IdGen;
use ardia_state::model::Orientation;
use ardia_state::state::BrowserState;
use ardia_state::{GroupId, TabId, WindowId};
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

const LONGEST: usize = 4;
const OUTER: &str = "Outer";
const INNER: &str = "Inner";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Pin,
    Unpin,
    LoadNewTab,
    ClosePage,
    MovePageOut,
    Split,
    SplitWithTabOutside,
    Unsplit,
    MoveFolderOut,
    MoveFolderIn,
}

type Turn = (Step, &'static str, usize);

const ONE_FOLDER: [Step; 8] = [
    Step::SplitWithTabOutside,
    Step::Pin,
    Step::Unpin,
    Step::LoadNewTab,
    Step::ClosePage,
    Step::MovePageOut,
    Step::Split,
    Step::Unsplit,
];

const NESTED_FOLDERS: [Step; 8] = [
    Step::Pin,
    Step::Unpin,
    Step::LoadNewTab,
    Step::ClosePage,
    Step::MovePageOut,
    Step::Split,
    Step::MoveFolderOut,
    Step::MoveFolderIn,
];

struct Scene {
    w: World,
    windows: [WindowId; 2],
}

fn pin(group: &GroupId, pinned: bool) -> Action {
    Action::UpdateGroup {
        group: group.clone(),
        patch: GroupPatch {
            pinned: Some(pinned),
            ..GroupPatch::default()
        },
    }
}

fn load(tab: &TabId, url: String) -> Action {
    Action::UpdatePage {
        tab: tab.clone(),
        update: PageUpdate {
            url: Some(url),
            ..PageUpdate::default()
        },
    }
}

fn nest(group: &GroupId, pinned: bool, parent: Option<GroupId>) -> Action {
    Action::MoveGroup {
        group: group.clone(),
        before: None,
        pinned,
        parent,
    }
}

impl Scene {
    fn in_two_windows() -> Scene {
        let mut w = World::new();
        let windows = [w.open(), w.open()];
        w.set_setting("shareTabsAcrossWindows", true);
        Scene { w, windows }
    }

    fn folder(&mut self, name: &str, pages: &[&str]) -> GroupId {
        let window = self.windows[0].clone();
        let tab = NewTab::default();
        let new_tab = Action::NewTab {
            window: window.clone(),
            tab,
        };
        let mut tabs = vec![self.w.act(new_tab).tab.expect("a New Tab page")];
        for page in pages {
            tabs.push(
                self.w
                    .open_tab(&window, &format!("https://{page}.example/")),
            );
        }
        let made = self.w.act(Action::GroupTabs {
            tabs,
            name: name.into(),
            pinned: false,
        });
        made.group.expect("a folder")
    }

    fn with_a_pinned_folder() -> Scene {
        let mut scene = Scene::in_two_windows();
        let folder = scene.folder(OUTER, &["one", "two"]);
        scene.w.act(pin(&folder, true));
        scene
    }

    fn with_nested_folders() -> Scene {
        let mut scene = Scene::in_two_windows();
        let outer = scene.folder(OUTER, &["outer"]);
        let inner = scene.folder(INNER, &["inner"]);
        scene.w.act(nest(&inner, false, Some(outer.clone())));
        scene.w.act(pin(&outer, true));
        scene.w.act(pin(&outer, false));
        for window in [0, 1] {
            for name in [OUTER, INNER] {
                let folder = scene.named(name, window).expect("the folder is there");
                assert!(!folder.pinned);
                let mut urls = folder.tab_ids.iter().map(|t| &scene.w.state.tabs[t].url);
                assert!(urls.any(String::is_empty), "{name} has a New Tab page");
            }
        }
        scene
    }

    fn folders(&self, window: usize) -> Vec<&TabGroup> {
        let groups = self.w.state.groups.values();
        groups
            .filter(|g| g.window_id == self.windows[window])
            .map(|g| g.as_ref())
            .collect()
    }

    fn named(&self, name: &str, window: usize) -> Option<&TabGroup> {
        self.folders(window).into_iter().find(|g| g.name == name)
    }

    fn action(&self, (step, name, window): Turn) -> Option<Action> {
        let s = &self.w.state;
        let folder = self.named(name, window)?;
        let own = |t: &&TabId| s.group_of(t.as_str()).is_some_and(|g| g.id == folder.id);
        let is_blank = |t: &&TabId| s.tabs[*t].url.is_empty();
        let own_tabs = || folder.tab_ids.iter().filter(own);
        let page = || own_tabs().find(|t| !is_blank(t)).cloned();
        let in_split = |t: &TabId| s.split_of(t.as_str()).is_some();
        Some(match step {
            Step::Pin if !folder.pinned && folder.parent_id.is_none() => pin(&folder.id, true),
            Step::Unpin if folder.pinned && folder.parent_id.is_none() => pin(&folder.id, false),
            Step::MoveFolderOut if folder.parent_id.is_some() => {
                nest(&folder.id, folder.pinned, None)
            }
            Step::MoveFolderIn if name == INNER && folder.parent_id.is_none() => {
                let outer = self.named(OUTER, window)?;
                nest(&folder.id, folder.pinned, Some(outer.id.clone()))
            }
            Step::Pin | Step::Unpin | Step::MoveFolderOut | Step::MoveFolderIn => return None,
            Step::LoadNewTab => load(
                own_tabs().find(is_blank)?,
                format!("https://loaded{window}.example/"),
            ),
            Step::ClosePage => Action::CloseTabs {
                tabs: vec![page()?],
                last_closes_window: false,
            },
            Step::MovePageOut => Action::RemoveFromGroups {
                tabs: vec![page()?],
            },
            Step::Split => {
                let mut tabs: Vec<TabId> = own_tabs().cloned().collect();
                tabs.retain(|t| !in_split(t));
                tabs.truncate(2);
                if tabs.len() < 2 {
                    return None;
                }
                Action::SplitTabs {
                    tabs,
                    orientation: Orientation::Horizontal,
                }
            }
            Step::SplitWithTabOutside => {
                let order = &s.windows.get(&self.windows[window])?.tab_ids;
                let is_outside = |t: &&TabId| s.group_of(t.as_str()).is_none() && !in_split(t);
                let outside = order.iter().find(is_outside)?.clone();
                Action::SplitTabs {
                    tabs: vec![outside, page().filter(|t| !in_split(t))?],
                    orientation: Orientation::Horizontal,
                }
            }
            Step::Unsplit => {
                let mut splits = s.splits.values();
                let split = splits.find(|v| v.window_id == self.windows[window])?;
                Action::Unsplit {
                    split: split.id.clone(),
                }
            }
        })
    }

    fn after(&self, turn: Turn) -> Option<Scene> {
        let action = self.action(turn)?;
        let mut w = World::from_state(self.w.state.clone());
        w.now = self.w.now + 1;
        w.ids = IdGen::with_launch(format!("step{}", w.now));
        w.try_act(action).ok()?;
        let windows = self.windows.clone();
        Some(Scene { w, windows })
    }

    fn folder_twice(&self) -> Option<String> {
        (0..2).find_map(|window| {
            let folders = self.folders(window);
            let keys: BTreeSet<_> = folders.iter().map(|g| (g.pinned, g.pin_key())).collect();
            let names: BTreeSet<_> = folders.iter().map(|g| &g.name).collect();
            let what = if keys.len() < folders.len() {
                "one folder twice"
            } else if names.len() < folders.len() {
                "two folders that look the same"
            } else {
                return None;
            };
            Some(format!("{what} in window {window}: {folders:?}"))
        })
    }

    fn fault(&self) -> Option<String> {
        self.folder_twice().or_else(|| {
            let checked = catch_unwind(AssertUnwindSafe(|| check_invariants(&self.w.state)));
            let said = checked.err()?;
            Some(said.downcast_ref::<String>().cloned().unwrap_or_default())
        })
    }

    fn holds_only_unshared_tabs(&self) -> bool {
        let s: &BrowserState = &self.w.state;
        let unshared = |t: &TabId| s.tabs[t].url.is_empty() || s.split_of(t.as_str()).is_some();
        let mut groups = s.groups.values();
        groups.any(|g| !g.pinned && g.tab_ids.iter().all(unshared))
    }
}

#[derive(Default)]
struct Seen {
    walked: usize,
    only_unshared: usize,
    broken: Vec<(Vec<Turn>, String)>,
}

impl Seen {
    fn walk(&mut self, from: &Scene, steps: &[Step], names: &[&'static str], path: &[Turn]) {
        if path.len() == LONGEST {
            return;
        }
        for (step, name, window) in steps
            .iter()
            .flat_map(|step| names.iter().map(move |name| (*step, *name)))
            .flat_map(|(step, name)| [(step, name, 0), (step, name, 1)])
        {
            let Some(next) = from.after((step, name, window)) else {
                continue;
            };
            let mut path = path.to_vec();
            path.push((step, name, window));
            self.walked += 1;
            self.only_unshared += usize::from(next.holds_only_unshared_tabs());
            if let Some(said) = next.fault() {
                self.broken.push((path, said));
                continue;
            }
            self.walk(&next, steps, names, &path);
        }
    }

    fn found_nothing(mut self) {
        println!(
            "{} steps walked, {} with a folder of unshared tabs only",
            self.walked, self.only_unshared
        );
        self.broken.sort_by_key(|(path, _)| path.len());
        let shortest: Vec<_> = self.broken.iter().take(5).collect();
        assert!(
            shortest.is_empty(),
            "{} faults: {shortest:#?}",
            self.broken.len()
        );
        assert!(self.only_unshared > 0, "the walk meets the case at all");
    }
}

#[test]
fn every_mix_of_up_to_four_steps_keeps_a_folder_once_in_each_window() {
    let mut seen = Seen::default();
    seen.walk(&Scene::with_a_pinned_folder(), &ONE_FOLDER, &[OUTER], &[]);
    seen.found_nothing();
}

#[test]
fn every_mix_of_up_to_four_steps_keeps_nested_folders_once_and_their_tabs_in_one_place() {
    let mut seen = Seen::default();
    let start = Scene::with_nested_folders();
    seen.walk(&start, &NESTED_FOLDERS, &[OUTER, INNER], &[]);
    seen.found_nothing();
}

fn after_all(mut scene: Scene, turns: &[Turn]) -> Scene {
    for turn in turns {
        scene = scene.after(*turn).expect("the step works");
        check_invariants(&scene.w.state);
    }
    scene
}

#[test]
fn a_folder_left_with_its_new_tab_page_takes_the_next_page_in_every_window() {
    let turns = [
        (Step::Unpin, OUTER, 0),
        (Step::ClosePage, OUTER, 0),
        (Step::ClosePage, OUTER, 0),
        (Step::LoadNewTab, OUTER, 0),
    ];
    let scene = after_all(Scene::with_a_pinned_folder(), &turns);
    let loaded = "https://loaded0.example/";
    let mut keys = BTreeSet::new();
    for window in [0, 1] {
        let folders = scene.folders(window);
        assert_eq!(folders.len(), 1, "window {window}: {folders:?}");
        let mut urls = folders[0]
            .tab_ids
            .iter()
            .map(|t| &scene.w.state.tabs[t].url);
        assert!(urls.any(|url| url == loaded), "window {window}");
        keys.insert(folders[0].pin_key().to_owned());
    }
    assert_eq!(keys.len(), 1, "both windows show the same folder");
}

#[test]
fn a_folder_that_moves_out_of_another_takes_its_new_tab_page_along_in_every_window() {
    let turns = [
        (Step::ClosePage, INNER, 0),
        (Step::ClosePage, OUTER, 0),
        (Step::MoveFolderOut, INNER, 0),
        (Step::LoadNewTab, INNER, 0),
    ];
    let scene = after_all(Scene::with_nested_folders(), &turns);
    for window in [0, 1] {
        let inner = scene.named(INNER, window).expect("the inner folder");
        let outer = scene.named(OUTER, window).expect("the outer folder");
        assert_eq!(inner.parent_id, None, "window {window}");
        let shared: Vec<_> = inner
            .tab_ids
            .iter()
            .filter(|t| outer.tab_ids.contains(t))
            .collect();
        assert!(shared.is_empty(), "window {window}: {shared:?} is in both");
    }
}

#[test]
fn pinning_a_folder_keeps_the_new_tab_page_on_screen_in_the_other_window() {
    for from in [0, 1] {
        let mut scene = after_all(Scene::with_a_pinned_folder(), &[(Step::Unpin, OUTER, 0)]);
        let other = 1 - from;
        let tabs = scene.folders(other)[0].tab_ids.clone();
        let is_blank = |t: &&TabId| scene.w.state.tabs[*t].url.is_empty();
        let blank = tabs.iter().find(is_blank).expect("a New Tab page").clone();
        scene.w.act(Action::ActivateTab { tab: blank.clone() });
        let scene = after_all(scene, &[(Step::Pin, OUTER, from)]);
        let folders = scene.folders(other);
        assert_eq!(folders.len(), 1, "pinned in window {from}: {folders:?}");
        assert!(folders[0].pinned && folders[0].tab_ids.contains(&blank));
        assert_eq!(scene.w.active(&scene.windows[other]), blank);
        let keys = |window: usize| -> Vec<&str> {
            let tabs = scene.folders(window)[0].tab_ids.iter();
            tabs.map(|t| scene.w.state.tabs[t].pin_key()).collect()
        };
        assert_eq!(keys(0), keys(1), "both windows show the same pins");
        assert_eq!(keys(0).len(), tabs.len(), "one New Tab page");
    }
}

#[test]
fn a_split_of_the_other_window_stays_open_when_the_folder_is_pinned() {
    let turns = [(Step::Unpin, OUTER, 0), (Step::Split, OUTER, 1)];
    let scene = after_all(Scene::with_a_pinned_folder(), &turns);
    let panes: Vec<TabId> = {
        let split = scene.w.state.splits.values().next().expect("a split");
        split.tab_ids()
    };
    let scene = after_all(scene, &[(Step::Pin, OUTER, 0)]);
    assert_eq!(scene.folders(1).len(), 1);
    let split = scene.w.state.splits.values().next().expect("the split");
    assert_eq!(split.tab_ids(), panes);
    for pane in &panes {
        assert_eq!(scene.w.state.tabs[pane].window_id, scene.windows[1]);
    }
}

#[test]
fn a_renamed_new_tab_page_looks_the_same_in_every_window_when_its_folder_is_pinned() {
    for from in [0, 1] {
        let mut scene = after_all(Scene::with_a_pinned_folder(), &[(Step::Unpin, OUTER, 0)]);
        let blank_in = |scene: &Scene, window: usize| -> TabId {
            let tabs = &scene.folders(window)[0].tab_ids;
            let is_blank = |t: &&TabId| scene.w.state.tabs[*t].url.is_empty();
            tabs.iter().find(is_blank).expect("a New Tab page").clone()
        };
        let tab = blank_in(&scene, from);
        let kept = blank_in(&scene, 1 - from);
        scene.w.act(Action::RenameTab {
            tab: tab.clone(),
            title: Some("Plans".into()),
        });
        scene.w.act(Action::SetTabIcon {
            tab,
            icon: Some("symbol:star.fill".into()),
        });
        let scene = after_all(scene, &[(Step::Pin, OUTER, from)]);
        assert_eq!(blank_in(&scene, 1 - from), kept, "the page there stays");
        for window in [0, 1] {
            let tab = &scene.w.state.tabs[&blank_in(&scene, window)];
            assert_eq!(tab.custom_title.as_deref(), Some("Plans"), "{window}");
            let icon = tab.custom_icon.as_deref();
            assert_eq!(icon, Some("symbol:star.fill"), "{window}");
        }
    }
}
