use crate::common::{World, check_invariants, reloaded};
use ardia_state::actions::{Action, GroupPatch, ProfileLane, ProfilePatch};
use ardia_state::ids::{GroupId, ProfileId, TabId, WindowId};
use ardia_state::model::{Orientation, TabPin};
use ardia_state::splits::SplitSide;
use ardia_state::sync_writes;
use ardia_state::tabs::Tab;
use ardia_state::windows::WindowKind;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const MAIL: &str = "https://mail.example/";

struct TwoWindows {
    w: World,
    windows: [WindowId; 2],
    pages: [TabId; 2],
    folders: Option<[GroupId; 2]>,
}

fn activate(w: &mut World, tab: &TabId) {
    w.act(Action::ActivateTab { tab: tab.clone() });
}

fn in_two_windows(in_folder: bool) -> TwoWindows {
    let mut w = World::new();
    let first = w.open();
    let mail = w.open_tab(&first, MAIL);
    if in_folder {
        let made = w.act(Action::CreateGroup {
            tabs: vec![mail.clone()],
            name: "Work".into(),
        });
        let patch = GroupPatch {
            pinned: Some(true),
            ..GroupPatch::default()
        };
        let group = made.group.expect("a folder");
        w.act(Action::UpdateGroup { group, patch });
    } else {
        w.set_pin(&mail, Some(TabPin::Row));
    }
    let second = w.open();
    let of = |w: &World, window: &WindowId| {
        let mut tabs = w.state.tabs.values();
        let copy = tabs.find(|t| t.window_id == *window && t.pin_key() == mail.as_str());
        copy.expect("the pin is in both windows").id.clone()
    };
    let pages = [of(&w, &first), of(&w, &second)];
    for page in &pages {
        activate(&mut w, page);
    }
    let pages = [of(&w, &first), of(&w, &second)];
    let folder = |window: &WindowId| {
        let mut groups = w.state.groups.values();
        groups
            .find(|g| g.window_id == *window)
            .map(|g| g.id.clone())
    };
    let folders = folder(&first).zip(folder(&second)).map(|(a, b)| [a, b]);
    assert_eq!(folders.is_some(), in_folder);
    TwoWindows {
        w,
        windows: [first, second],
        pages,
        folders,
    }
}

impl TwoWindows {
    fn keys(&self) -> [&str; 2] {
        let key = |id: &TabId| self.w.state.tabs[id].pin_key();
        [key(&self.pages[0]), key(&self.pages[1])]
    }

    fn are_apart(&self, case: &str) {
        let [a, b] = self.keys();
        assert_ne!(a, b, "{case}");
        check_invariants(&self.w.state);
    }
}

#[test]
fn unpinning_in_either_window_leaves_the_same_two_keys() {
    let mut left = Vec::new();
    for from in [0, 1] {
        let mut t = in_two_windows(false);
        let page = t.pages[from].clone();
        t.w.set_pin(&page, None);
        t.are_apart(&format!("window {from}"));
        left.push(t.keys().map(str::to_owned));
    }
    assert_eq!(left[0], left[1]);
}

#[test]
fn a_page_that_leaves_its_folder_in_either_window_has_a_key_of_its_own() {
    for from in [0, 1] {
        for way in ["ungroup", "unpin", "leave", "split"] {
            let case = format!("{way} in window {from}");
            let mut t = in_two_windows(true);
            let group = t.folders.clone().expect("folders")[from].clone();
            let page = t.pages[from].clone();
            let action = match way {
                "ungroup" => Action::Ungroup { group },
                "unpin" => Action::UpdateGroup {
                    group,
                    patch: GroupPatch {
                        pinned: Some(false),
                        ..GroupPatch::default()
                    },
                },
                "leave" => Action::RemoveFromGroups { tabs: vec![page] },
                _ => {
                    let window = t.windows[from].clone();
                    let other = t.w.open_tab(&window, "https://other.example/");
                    Action::SplitTabs {
                        tabs: vec![other, page],
                        orientation: Orientation::Horizontal,
                    }
                }
            };
            t.w.act(action);
            check_invariants(&t.w.state);
            if way != "split" {
                t.are_apart(&case);
            }
        }
    }
}

#[test]
fn a_page_that_comes_back_from_another_profile_leaves_the_key_to_the_page_that_stayed() {
    for in_folder in [false, true] {
        for from in [0, 1] {
            let case = format!("in a folder {in_folder}, window {from}");
            let mut t = in_two_windows(in_folder);
            let home = t.w.default_profile();
            let work = t.w.create_profile("Work");
            let stays = t.pages[1 - from].clone();
            let go = |t: &mut TwoWindows, profile: &ProfileId| {
                t.w.act(Action::MoveTabsToProfile {
                    tabs: vec![t.pages[from].clone()],
                    profile: profile.clone(),
                    before: None,
                    background: false,
                });
                check_invariants(&t.w.state);
            };
            go(&mut t, &work);
            let was = t.w.state.tabs[&stays].pin_key().to_owned();
            go(&mut t, &home);
            let now = t.w.state.tabs.get(&stays).map(|t| t.pin_key());
            assert!(now.is_none_or(|key| key == was), "{case}: {now:?}, {was}");
        }
    }
}

#[test]
fn a_shared_top_app_keeps_its_key_when_it_moves_next_to_a_page_with_it() {
    let mut t = in_two_windows(false);
    let home = t.w.default_profile();
    let work = t.w.create_profile("Work");
    let [moves, stays] = t.pages.clone();
    let go = |w: &mut World, profile: &ProfileId| {
        w.act(Action::MoveTabsToProfile {
            tabs: vec![moves.clone()],
            profile: profile.clone(),
            before: None,
            background: false,
        });
        check_invariants(&w.state);
    };
    go(&mut t.w, &work);
    t.w.set_pin(&moves, Some(TabPin::TILE));
    let key = t.w.state.tabs[&moves].pin_key().to_owned();
    assert_eq!(t.w.state.tabs[&stays].pin_key(), key);
    t.w.act(Action::ShareProfileData {
        profile: work.clone(),
        with: home.clone(),
    });
    for profile in [work, home] {
        let patch = ProfilePatch {
            share_top_apps: Some(true),
            ..ProfilePatch::default()
        };
        t.w.act(Action::UpdateProfile { profile, patch });
        check_invariants(&t.w.state);
    }
    let tiles = t.w.state.tabs.values().filter(|t| t.is_pinned());
    let keys: BTreeSet<&str> = tiles.map(|t| t.pin_key()).collect();
    assert_eq!(keys, BTreeSet::from([key.as_str()]));
    assert!(!t.w.state.tabs[&stays].is_pinned());
}

#[test]
fn pages_saved_with_one_key_are_told_apart_when_the_session_loads() {
    for in_folder in [false, true] {
        let mut t = in_two_windows(in_folder);
        let key = t.keys()[0].to_owned();
        let page = t.pages[1].clone();
        match t.folders.clone() {
            Some([_, group]) => drop(t.w.act(Action::Ungroup { group })),
            None => drop(t.w.set_pin(&page, None)),
        }
        let tabs = Arc::make_mut(&mut t.w.state.tabs);
        for page in &t.pages {
            let tab = Arc::make_mut(tabs.get_mut(page).expect("both pages are open"));
            tab.pin_key = (page.as_str() != key).then(|| key.clone());
        }
        assert_eq!(t.keys(), [key.as_str(), key.as_str()]);
        t.w.state = reloaded(&t.w.state, t.w.now + 1);
        t.are_apart(&format!("in a folder {in_folder}"));
        assert!(t.keys().contains(&key.as_str()), "one of them keeps it");
        let again = reloaded(&t.w.state, t.w.now + 2);
        let keys = t.pages.each_ref().map(|page| again.tabs[page].pin_key());
        assert_eq!(keys, t.keys(), "the next load changes nothing");
    }
}

#[test]
fn a_pin_that_sync_brings_keeps_its_key_and_the_page_that_had_it_gets_another() {
    for from_sync in [true, false] {
        let mut w = World::new();
        let window = w.open();
        let page = w.open_tab(&window, MAIL);
        let mut next = w.state.clone();
        let arrives = TabId::new("tab-arrives");
        let home = w.default_profile();
        let mut pin = Tab::new(
            arrives.clone(),
            window.clone(),
            home,
            MAIL.to_owned(),
            w.now,
        );
        pin.pin = Some(TabPin::Row);
        pin.pinned_url = Some(MAIL.into());
        pin.pin_key = Some(page.to_string());
        Arc::make_mut(&mut next.tabs).insert(arrives.clone(), Arc::new(pin));
        let windows = Arc::make_mut(&mut next.windows);
        let shown = windows.get_mut(&window).expect("the window");
        Arc::make_mut(shown).tab_ids.insert(0, arrives.clone());
        let settle = || next.settled_after(&w.state, w.now + 1, &w.ids);
        let settled = if from_sync {
            sync_writes::from_sync(settle)
        } else {
            settle()
        };
        check_invariants(&settled);
        let keeps = if from_sync { &arrives } else { &page };
        let key = settled.tabs[keeps].pin_key();
        assert_eq!(key, page.as_str(), "from sync {from_sync}");
    }
}

#[test]
fn every_page_of_a_large_folder_ungrouped_in_the_second_window_has_its_own_key() {
    let mut w = World::new();
    let first = w.open();
    let address = |n: usize| format!("https://page-{n}.example/");
    let tabs: Vec<TabId> = (0..40).map(|n| w.open_tab(&first, &address(n))).collect();
    let name = "Work".to_owned();
    w.act(Action::GroupTabs {
        tabs: tabs.clone(),
        name,
        pinned: true,
    });
    let second = w.open();
    for tab in &tabs {
        activate(&mut w, tab);
    }
    let mut folders = w.state.groups.values();
    let folder = folders.find(|g| g.window_id == second);
    let group = folder.expect("the folder is in both windows").id.clone();
    w.act(Action::Ungroup { group });
    check_invariants(&w.state);
    let pages = w.state.tabs.values().filter(|t| t.url.contains("page-"));
    let pages: Vec<&str> = pages.map(|t| t.pin_key()).collect();
    let keys: BTreeSet<&str> = pages.iter().copied().collect();
    assert!(pages.len() > tabs.len(), "pages stay in both windows");
    assert_eq!(keys.len(), pages.len());
}

#[test]
fn copies_of_one_pin_keep_sharing_their_key() {
    for in_folder in [false, true] {
        let mut t = in_two_windows(in_folder);
        let [a, b] = t.keys();
        assert_eq!(a, b);
        let window = t.windows[1].clone();
        t.w.open_tab(&window, "https://other.example/");
        t.w.open();
        let [a, b] = t.keys();
        assert_eq!(a, b);
        check_invariants(&t.w.state);
    }
}

#[derive(Clone, Copy, Debug)]
enum Left {
    Blank,
    BlankInAFolder,
    SplitPane,
}

fn keys_held_twice(w: &World) -> Vec<String> {
    let mut held: BTreeMap<&str, usize> = BTreeMap::new();
    for tab in w.state.tabs.values().filter(|t| t.pin.is_none()) {
        *held.entry(tab.pin_key()).or_default() += 1;
    }
    let twice = held.into_iter().filter(|(_, tabs)| *tabs > 1);
    twice.map(|(key, _)| key.to_owned()).collect()
}

#[test]
fn every_tab_has_its_own_key_once_sharing_is_turned_off() {
    for left in [Left::Blank, Left::BlankInAFolder, Left::SplitPane] {
        for front in [0, 1] {
            let mut w = World::new();
            let first = w.open();
            let blank = w.active(&first);
            let app = w.open_tab(&first, "https://app.example/");
            w.set_pin(&app, Some(TabPin::TILE));
            let page = w.open_tab(&first, MAIL);
            if matches!(left, Left::SplitPane) {
                let other = w.open_tab(&first, "https://other.example/");
                w.act(Action::SplitTabs {
                    tabs: vec![page.clone(), other],
                    orientation: Orientation::Horizontal,
                });
                w.act(Action::DropPinnedRows {
                    tabs: vec![page.clone()],
                    before: None,
                });
            }
            let windows = [first, w.open()];
            let shared = match left {
                Left::Blank | Left::BlankInAFolder => blank.to_string(),
                Left::SplitPane => page.to_string(),
            };
            w.set_setting("shareTabsAcrossWindows", true);
            match left {
                Left::Blank | Left::BlankInAFolder => {
                    let made = w.act(Action::CreateGroup {
                        tabs: vec![blank],
                        name: "Later".into(),
                    });
                    let group = made.group.expect("a folder");
                    for pinned in [true, false] {
                        let patch = GroupPatch {
                            pinned: Some(pinned),
                            ..GroupPatch::default()
                        };
                        let group = group.clone();
                        w.act(Action::UpdateGroup { group, patch });
                    }
                    if matches!(left, Left::Blank) {
                        w.act(Action::Ungroup { group });
                    }
                }
                Left::SplitPane => {
                    let mut listed = w.order(&windows[1]).into_iter();
                    let copy = listed.find(|id| w.state.tabs[id].pin_key() == page.as_str());
                    let anchor = w.active(&windows[1]);
                    w.act(Action::DropIntoSplit {
                        tab: copy.expect("a copy"),
                        anchor,
                        side: SplitSide::Left,
                    });
                }
            }
            let case = format!("{left:?} with window {front} in front");
            let tabs = w.state.tabs.values();
            let tabs: Vec<_> = tabs.map(|t| (&t.window_id, &t.id, t.pin_key())).collect();
            assert!(keys_held_twice(&w).contains(&shared), "{case}: {tabs:?}");
            check_invariants(&w.state);
            w.act(Action::FocusWindow {
                window: windows[front].clone(),
            });
            let pages = |w: &World| -> BTreeSet<TabId> {
                let with_page = w.state.tabs.values().filter(|t| t.page.has_page());
                with_page.map(|t| t.id.clone()).collect()
            };
            let before = pages(&w);
            w.set_setting("shareTabsAcrossWindows", false);
            assert_eq!(keys_held_twice(&w), Vec::<String>::new(), "{case}");
            assert_eq!(pages(&w), before, "{case}: every page stays open");
            let mut pins: BTreeMap<&str, usize> = BTreeMap::new();
            for pin in w.state.tabs.values().filter(|t| t.pin.is_some()) {
                *pins.entry(pin.pin_key()).or_default() += 1;
            }
            assert_eq!(pins[app.as_str()], 2, "{case}: {pins:?}");
            assert!(pins.values().all(|copies| *copies == 2), "{case}: {pins:?}");
            check_invariants(&w.state);
            let saved = reloaded(&w.state, w.now);
            check_invariants(&saved);
            w.set_setting("shareTabsAcrossWindows", true);
            assert!(before.is_subset(&pages(&w)), "{case}: shared again");
            check_invariants(&w.state);
        }
    }
}

#[test]
fn undoing_a_clear_gives_a_page_the_key_it_had_and_not_the_one_of_its_old_pin() {
    let mut w = World::new();
    let first = w.open();
    let home = w.default_profile();
    let away = w.create_profile("Away");
    let mail = w.open_tab(&first, MAIL);
    w.set_pin(&mail, Some(TabPin::Row));
    let tabs = vec![mail.clone()];
    let torn = w.act(Action::TearOffTabs {
        tabs: tabs.clone(),
        frame: None,
    });
    let second = torn.window.expect("a window of its own");
    w.act(Action::MoveTabsToProfile {
        tabs: tabs.clone(),
        profile: away,
        before: None,
        background: false,
    });
    w.act(Action::DropTabsInProfile {
        tabs,
        profile: home,
        before: None,
        lane: ProfileLane::List(None),
    });
    let page = &w.state.tabs[&mail];
    let key = page.pin_key().to_owned();
    assert!(page.pin.is_none());
    assert_ne!(key, mail.as_str(), "the pin that stayed has the first key");
    w.act(Action::ClearUnpinned {
        window: second.clone(),
    });
    assert!(!w.state.tabs.contains_key(&mail));
    w.act(Action::UndoClear { window: second });
    assert_eq!(w.state.tabs[&mail].pin_key(), key);
    check_invariants(&w.state);
}

#[test]
fn a_page_that_undo_brings_back_gets_a_new_key_if_another_tab_has_its_key_by_then() {
    let mut w = World::new();
    let first = w.open();
    let mail = w.open_tab(&first, MAIL);
    w.open_tab(&first, "https://front.example/");
    let second = w.open();
    w.act(Action::ClearUnpinned {
        window: first.clone(),
    });
    assert!(!w.state.tabs.contains_key(&mail));
    let arrived = w.open_tab(&second, MAIL);
    let tabs = Arc::make_mut(&mut w.state.tabs);
    let tab = Arc::make_mut(tabs.get_mut(&arrived).expect("open"));
    tab.pin_key = Some(mail.to_string());
    check_invariants(&w.state);
    w.act(Action::UndoClear { window: first });
    let keys = [&mail, &arrived].map(|id| w.state.tabs[id].pin_key());
    assert_ne!(keys[0], keys[1]);
    assert_eq!(keys[1], mail.as_str(), "the tab that was open keeps it");
    check_invariants(&w.state);
}

#[test]
fn nothing_moves_into_a_little_ardia_window() {
    for in_folder in [false, true] {
        let mut t = in_two_windows(in_folder);
        let open = t.w.open_tab(&t.windows[0], "https://news.example/");
        let little = t.w.act(Action::OpenWindow {
            kind: WindowKind::LittleArdia,
            profile: None,
            url: Some("https://little.example/".into()),
            frame: None,
        });
        let window = little.window.expect("Little Ardia");
        let mut moves = Vec::new();
        for tab in [&t.pages[0], &t.pages[1], &open] {
            let tabs = vec![tab.clone()];
            moves.extend([
                Action::MoveTab {
                    tab: tab.clone(),
                    window: window.clone(),
                    index: 0,
                },
                Action::MoveTabs {
                    tabs: tabs.clone(),
                    window: window.clone(),
                    before: None,
                },
                Action::MoveTabsBehind {
                    tabs,
                    window: window.clone(),
                    before: None,
                },
            ]);
        }
        for group in t.folders.iter().flatten() {
            moves.push(Action::MoveGroupToWindow {
                group: group.clone(),
                window: window.clone(),
            });
        }
        let before = t.w.state.session_json();
        for action in moves {
            let shown = format!("{action:?}");
            assert!(t.w.try_act(action).is_err(), "{shown}");
            assert_eq!(t.w.state.session_json(), before, "{shown}");
        }
        check_invariants(&t.w.state);
    }
}
