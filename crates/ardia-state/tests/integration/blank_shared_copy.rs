use crate::common::{World, check_invariants, reloaded};
use ardia_state::actions::{Action, GroupPatch, NewTab};
use ardia_state::closed::ClosedGroup;
use ardia_state::ids::{GroupId, TabId, WindowId};
use ardia_state::model::TabPin;
use ardia_state::pin_share::holder_of_page;
use ardia_state::splits::SplitSide;
use ardia_state::windows::WindowKind;

const PAGE: &str = "https://found.example/page";
const NORMAL: &str = "https://normal.example/";

fn new_tab(window: &WindowId, url: Option<&str>) -> Action {
    Action::NewTab {
        window: window.clone(),
        tab: NewTab {
            url: url.map(str::to_owned),
            ..NewTab::default()
        },
    }
}

fn open_window(kind: WindowKind) -> Action {
    Action::OpenWindow {
        kind,
        profile: None,
        url: None,
        frame: None,
    }
}

fn close(tabs: Vec<TabId>) -> Action {
    Action::CloseTabs {
        tabs,
        last_closes_window: false,
    }
}

fn recorded(w: &World) -> &ClosedGroup {
    let closed = &w.state.closed;
    let entry = closed.deleted_groups.iter().chain(&closed.groups).next();
    entry.expect("the group is recorded")
}

fn group_urls(w: &World) -> Vec<Vec<String>> {
    let url = |id: &TabId| w.state.tabs[id].url.clone();
    let groups = w.state.groups.values();
    let mut urls: Vec<Vec<String>> = groups
        .map(|g| g.tab_ids.iter().map(url).collect())
        .collect();
    urls.sort();
    urls
}

fn page_only_in_the_second_window(normal: bool, restart: bool) -> (World, GroupId, TabId) {
    let mut w = World::new();
    let one = w.open();
    w.open_tab(&one, "https://rest.example/");
    let blank = w.act(new_tab(&one, None)).tab.unwrap();
    let mut tabs = vec![blank.clone()];
    if normal {
        tabs.push(w.open_tab(&one, NORMAL));
    }
    let name = "G".to_owned();
    let group = w.act(Action::CreateGroup { tabs, name }).group.unwrap();
    w.act(Action::UpdateGroup {
        group: group.clone(),
        patch: GroupPatch {
            pinned: Some(true),
            ..GroupPatch::default()
        },
    });
    let two = w.open();
    let copy = |t: &&TabId| w.state.tabs[*t].pin_key() == blank.as_str();
    let copy = w.state.windows[&two].tab_ids.iter().find(copy).cloned();
    let copy = copy.expect("the second window shows the group");
    w.act(Action::Navigate {
        tab: copy.clone(),
        input: PAGE.into(),
    });
    if restart {
        w.state = reloaded(&w.state, w.now + 1);
    } else {
        w.act(Action::SleepTabs {
            tabs: vec![copy.clone()],
        });
    }
    assert_eq!(w.state.tabs[&blank].url, "");
    assert_eq!(w.state.tabs[&copy].url, PAGE);
    (w, group, copy)
}

#[test]
fn a_group_deleted_or_closed_where_its_tab_is_blank_brings_the_other_windows_page_back() {
    for normal in [false, true] {
        for restart in [false, true] {
            for delete in [false, true] {
                let case = format!("normal tab {normal}, restart {restart}, delete {delete}");
                let (mut w, group, copy) = page_only_in_the_second_window(normal, restart);
                let history = w.state.tabs[&copy].history_key();
                w.act(if delete {
                    Action::DeleteGroup { group }
                } else {
                    Action::CloseGroup { group }
                });
                assert!(w.state.groups.is_empty(), "{case}");
                assert!(w.state.tabs.values().all(|t| t.url != PAGE), "{case}");

                w.state = reloaded(&w.state, w.now + 1);
                let id = recorded(&w).id.clone();
                w.act(Action::RestoreClosed { id, window: None });
                check_invariants(&w.state);
                let mut wanted = vec![PAGE.to_owned()];
                wanted.extend(normal.then(|| NORMAL.to_owned()));
                assert_eq!(group_urls(&w), vec![wanted.clone(), wanted], "{case}");
                let back = w.state.tabs.values().filter(|t| t.url == PAGE);
                let mut histories = back.filter_map(|t| t.page.pending_restore());
                assert!(histories.any(|key| key == history.as_str()), "{case}");
            }
        }
    }
}

fn page_shared_by_two_windows_and_blank_in_the_first() -> (World, GroupId, TabId, [TabId; 2]) {
    let mut w = World::new();
    w.set_setting("shareTabsAcrossWindows", true);
    let one = w.open();
    w.open_tab(&one, "https://rest.example/");
    let blank = w.act(new_tab(&one, None)).tab.unwrap();
    let (tabs, name) = (vec![blank.clone()], "G".to_owned());
    let group = w.act(Action::CreateGroup { tabs, name }).group.unwrap();
    w.act(Action::MoveGroup {
        group: group.clone(),
        before: None,
        pinned: true,
        parent: None,
    });
    let copies = [w.open(), w.open()].map(|window| {
        let mut listed = w.state.windows[&window].tab_ids.iter();
        let copy = listed.find(|t| w.state.tabs[*t].pin_key() == blank.as_str());
        copy.expect("every window shows the group").clone()
    });
    for tab in &copies {
        let (tab, input) = (tab.clone(), PAGE.into());
        w.act(Action::Navigate { tab, input });
    }
    (w, group, blank, copies)
}

#[test]
fn a_blank_copy_closed_keeps_back_and_forward_of_the_window_that_holds_the_page() {
    let mut pointed_elsewhere = 0;
    for last_shown in [0, 1] {
        for how in ["close the group", "delete the group", "close the tab"] {
            let case = format!("last shown in {last_shown}, {how}");
            let (mut w, group, blank, copies) = page_shared_by_two_windows_and_blank_in_the_first();
            for shown in [1 - last_shown, last_shown] {
                let tab = copies[shown].clone();
                w.act(Action::ActivateTab { tab });
            }
            for shown in [1 - last_shown, last_shown] {
                let window = w.state.tabs[&copies[shown]].window_id.clone();
                w.open_tab(&window, NORMAL);
            }
            assert_eq!(w.state.tabs[&blank].url, "", "{case}");
            let mut holders = copies.iter().filter(|t| w.state.tabs[*t].page.has_page());
            let holder = holders.next().expect("one window holds the page").clone();
            assert!(
                holders.next().is_none(),
                "{case}: one page for both windows"
            );
            let of = |t: &TabId| holder_of_page(w.state.tabs.get(t).map(|t| &**t)).cloned();
            pointed_elsewhere +=
                usize::from(copies.iter().any(|t| of(t).as_ref() == Some(&holder)));
            let history = w.state.tabs[&holder].history_key();
            let tabs = vec![holder];
            w.act(Action::SleepTabs { tabs });

            w.act(match how {
                "close the group" => Action::CloseGroup { group },
                "delete the group" => Action::DeleteGroup { group },
                _ => Action::CloseSyncedTabs { tabs: vec![blank] },
            });
            assert!(w.state.tabs.values().all(|t| t.url != PAGE), "{case}");
            let closed = &w.state.closed;
            let groups = closed.groups.iter().chain(&closed.deleted_groups);
            let in_groups = groups.flat_map(|g| &g.tabs);
            let listed = in_groups.chain(closed.tabs.iter().map(|c| &c.tab));
            assert_eq!(listed.filter(|t| t.url == PAGE).count(), 1, "{case}");

            w.state = reloaded(&w.state, w.now + 1);
            if how == "close the tab" {
                w.act(Action::ReopenClosed { window: None });
            } else {
                let id = recorded(&w).id.clone();
                w.act(Action::RestoreClosed { id, window: None });
            }
            check_invariants(&w.state);
            let back = w.state.tabs.values().filter(|t| t.url == PAGE);
            let mut histories = back.filter_map(|t| t.page.pending_restore());
            assert!(histories.any(|key| key == history.as_str()), "{case}");
        }
    }
    assert!(
        pointed_elsewhere > 0,
        "no copy pointed to another window's page"
    );
}

#[test]
fn a_blank_tab_closed_by_a_shared_folder_records_the_other_windows_page() {
    for normal in [false, true] {
        for restart in [false, true] {
            let case = format!("normal tab {normal}, restart {restart}");
            let (mut w, group, copy) = page_only_in_the_second_window(normal, restart);
            let history = w.state.tabs[&copy].history_key();
            let blank = w.state.groups[&group].tab_ids[0].clone();
            assert_eq!(w.state.tabs[&blank].url, "", "{case}");
            w.act(Action::CloseSyncedTabs { tabs: vec![blank] });
            assert!(w.state.tabs.values().all(|t| t.url != PAGE), "{case}");

            w.state = reloaded(&w.state, w.now + 1);
            let closed = &w.state.closed.tabs;
            assert_eq!(closed.len(), 1, "{case}");
            assert_eq!(closed[0].tab.url, PAGE, "{case}");
            w.act(Action::ReopenClosed { window: None });
            check_invariants(&w.state);
            let mut back = w.state.tabs.values().filter(|t| t.url == PAGE);
            let back = back.next().expect("the page is open again");
            assert_eq!(
                back.page.pending_restore(),
                Some(history.as_str()),
                "{case}"
            );
        }
    }
}

#[test]
fn a_blank_tab_and_its_page_closed_together_are_recorded_once() {
    let (mut w, group, copy) = page_only_in_the_second_window(false, false);
    let blank = w.state.groups[&group].tab_ids[0].clone();
    w.act(Action::CloseSyncedTabs {
        tabs: vec![blank, copy],
    });
    let closed: Vec<&str> = w
        .state
        .closed
        .tabs
        .iter()
        .map(|c| c.tab.url.as_str())
        .collect();
    assert_eq!(closed, [PAGE]);
}

#[test]
fn a_group_whose_tabs_are_blank_in_every_window_is_still_not_recorded() {
    let mut w = World::new();
    let one = w.open();
    w.open_tab(&one, "https://rest.example/");
    let tabs = vec![w.act(new_tab(&one, None)).tab.unwrap()];
    let name = "G".to_owned();
    let group = w.act(Action::CreateGroup { tabs, name }).group.unwrap();
    w.act(Action::MoveGroup {
        group: group.clone(),
        before: None,
        pinned: true,
        parent: None,
    });
    w.open();
    w.act(Action::DeleteGroup { group });
    assert!(w.state.closed.deleted_groups.is_empty());
}

#[test]
fn the_steps_that_lost_a_page_for_good_bring_it_back() {
    let t = |id: &str| TabId::new(format!("tab-test-{id}"));
    let page = "https://d.io/path?q=1";
    let group = GroupId::new("g-test-c");
    let five = WindowId::new("w-test-5");
    let mut w = World::new();
    let one = w.open();
    let steps = vec![
        new_tab(&one, Some(page)),
        new_tab(&one, None),
        open_window(WindowKind::Main),
        new_tab(&one, None),
        Action::OpenSplitPane {
            window: one.clone(),
            side: SplitSide::Left,
            url: Some("pane.com".into()),
        },
        Action::DuplicateTab {
            tab: t("3"),
            background: false,
        },
        close(vec![t("4"), t("2")]),
        Action::CreateGroup {
            tabs: vec![t("7"), t("3")],
            name: "G".into(),
        },
        Action::SetPin {
            tab: t("3"),
            pin: Some(TabPin::TILE),
        },
        Action::CloseSyncedTabs { tabs: vec![t("d")] },
        Action::MoveTabs {
            tabs: vec![t("8")],
            window: one.clone(),
            before: Some(t("3")),
        },
        Action::FocusWindow {
            window: five.clone(),
        },
        Action::DuplicateTab {
            tab: t("7"),
            background: false,
        },
        Action::CloseDuplicateTabs {
            window: one.clone(),
        },
        Action::CleanUpTabs { tabs: vec![t("a")] },
        Action::MoveGroup {
            group: group.clone(),
            before: None,
            pinned: true,
            parent: None,
        },
        open_window(WindowKind::Incognito),
        new_tab(&one, None),
        Action::ReopenClosed { window: None },
        Action::Navigate {
            tab: t("j"),
            input: page.into(),
        },
        new_tab(&one, None),
        Action::ForgetTabs {
            tabs: vec![t("o"), t("8")],
        },
        close(vec![t("p")]),
        Action::TearOffTabs {
            tabs: vec![t("q")],
            frame: None,
        },
        Action::CloseWindow { window: five },
        Action::DuplicateGroup {
            group: group.clone(),
        },
        Action::CreateGroup {
            tabs: vec![t("f")],
            name: "G".into(),
        },
    ];
    for step in steps {
        w.act(step);
    }
    assert_eq!(w.state.tabs[&t("7")].url, "");
    assert_eq!(w.state.tabs[&t("v")].url, page);
    assert_eq!(w.state.tabs[&t("v")].pin_key(), "tab-test-7");

    w.act(Action::DeleteGroup { group });
    assert!(w.state.tabs.values().all(|t| t.url != page));
    w.state = reloaded(&w.state, w.now + 1);
    let entry = recorded(&w);
    assert_eq!(entry.tabs[0].url, page);
    let id = entry.id.clone();
    w.act(Action::RestoreClosed { id, window: None });
    check_invariants(&w.state);
    assert!(group_urls(&w).contains(&vec![page.to_owned()]));
}
