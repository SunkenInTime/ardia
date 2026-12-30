use crate::common::{World, check_invariants};
use state::actions::{Action, GroupPatch, NewTab};
use state::model::{Orientation, TabPin};
use state::settings::NewTabPosition;
use state::windows::WindowKind;
use state::{GroupId, TabId, WindowId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Loose,
    Folder,
    FoldedFolder,
    NestedFolder,
    SplitInFolder,
    PinnedRow,
    TopApp,
    PinnedFolder,
    NestedPinnedFolder,
    SplitInPinnedFolder,
}

const PLACES: [Place; 10] = [
    Place::Loose,
    Place::Folder,
    Place::FoldedFolder,
    Place::NestedFolder,
    Place::SplitInFolder,
    Place::PinnedRow,
    Place::TopApp,
    Place::PinnedFolder,
    Place::NestedPinnedFolder,
    Place::SplitInPinnedFolder,
];

const POSITIONS: [NewTabPosition; 3] = [
    NewTabPosition::Top,
    NewTabPosition::Bottom,
    NewTabPosition::NextToCurrent,
];

struct Scene {
    w: World,
    win: WindowId,
    current: TabId,
    after: TabId,
    folders: Vec<GroupId>,
}

fn folder(w: &mut World, tabs: &[&TabId], pinned: bool) -> GroupId {
    w.act(Action::GroupTabs {
        tabs: tabs.iter().map(|t| (*t).clone()).collect(),
        name: "Folder".into(),
        pinned,
    })
    .group
    .expect("a folder")
}

fn scene(place: Place, position: NewTabPosition, kind: WindowKind) -> Scene {
    let mut w = World::new();
    let win = w
        .act(Action::OpenWindow {
            kind,
            profile: None,
            url: None,
            frame: None,
        })
        .window
        .expect("a window");
    let [_, a, b, c, _] =
        ["first", "a", "b", "c", "last"].map(|name| w.open_tab(&win, &format!("{name}.com")));
    let mut after = a.clone();
    let folders = match place {
        Place::Loose => Vec::new(),
        Place::Folder | Place::FoldedFolder => vec![folder(&mut w, &[&a, &b, &c], false)],
        Place::NestedFolder | Place::NestedPinnedFolder => {
            let outer = folder(&mut w, &[&a, &b, &c], place == Place::NestedPinnedFolder);
            vec![folder(&mut w, &[&a, &b], false), outer]
        }
        Place::SplitInFolder | Place::SplitInPinnedFolder => {
            let made = folder(&mut w, &[&a, &b, &c], place == Place::SplitInPinnedFolder);
            w.act(Action::SplitTabs {
                tabs: vec![a.clone(), b.clone()],
                orientation: Orientation::Horizontal,
            });
            after = b.clone();
            vec![made]
        }
        Place::PinnedRow | Place::TopApp => {
            let pin = if place == Place::TopApp {
                TabPin::TILE
            } else {
                TabPin::Row
            };
            w.set_pin(&a, Some(pin));
            Vec::new()
        }
        Place::PinnedFolder => vec![folder(&mut w, &[&a, &b, &c], true)],
    };
    w.act(Action::ActivateTab { tab: a.clone() });
    if place == Place::FoldedFolder {
        w.act(Action::UpdateGroup {
            group: folders[0].clone(),
            patch: GroupPatch {
                collapsed: Some(true),
                ..GroupPatch::default()
            },
        });
    }
    w.set_setting("newTabPosition", position);
    assert_eq!(w.active(&win), a, "{place:?}");
    Scene {
        w,
        win,
        current: a,
        after,
        folders,
    }
}

fn open(s: &mut Scene, tab: NewTab) -> TabId {
    let opened =
        s.w.act(Action::NewTab {
            window: s.win.clone(),
            tab,
        })
        .tab
        .expect("a tab");
    check_invariants(&s.w.state);
    opened
}

fn index_of(s: &Scene, tab: &TabId) -> usize {
    s.w.order(&s.win)
        .iter()
        .position(|t| t == tab)
        .expect("a listed tab")
}

fn assert_joined(s: &Scene, new: &TabId, case: &str) {
    assert_eq!(index_of(s, new), index_of(s, &s.after) + 1, "{case}");
    assert_eq!(
        s.w.state.group_of(new.as_str()).map(|g| &g.id),
        s.folders.first(),
        "{case}"
    );
    for folder in &s.folders {
        assert!(s.w.state.groups[folder].tab_ids.contains(new), "{case}");
    }
}

#[test]
fn only_new_tab_below_the_current_tab_joins_its_folder() {
    for place in PLACES {
        for position in POSITIONS {
            let case = format!("{place:?} {position:?}");
            let mut command = scene(place, position, WindowKind::Main);
            let mut elsewhere = scene(place, position, WindowKind::Main);
            let new = open(&mut command, NewTab::by_command());
            let other = open(&mut elsewhere, NewTab::default());
            assert_eq!(command.w.active(&command.win), new, "{case}");
            assert!(
                elsewhere.w.state.group_of(other.as_str()).is_none(),
                "{case}: a tab not from New Tab stays out of folders"
            );
            if position == NewTabPosition::NextToCurrent && !command.folders.is_empty() {
                assert_joined(&command, &new, &case);
            } else {
                assert!(command.w.state.group_of(new.as_str()).is_none(), "{case}");
                assert_eq!(
                    index_of(&command, &new),
                    index_of(&elsewhere, &other),
                    "{case}"
                );
            }
        }
    }
}

#[test]
fn closing_the_new_tab_right_away_goes_back_and_leaves_the_folder_as_it_was() {
    for place in PLACES {
        for position in POSITIONS {
            let mut s = scene(place, position, WindowKind::Main);
            let order = s.w.order(&s.win);
            let members = |s: &Scene| {
                s.folders
                    .iter()
                    .map(|f| s.w.state.groups[f].tab_ids.clone())
                    .collect::<Vec<_>>()
            };
            let before = members(&s);
            let new = open(&mut s, NewTab::by_command());
            s.w.close(&[&new]);
            assert_eq!(s.w.active(&s.win), s.current, "{place:?} {position:?}");
            assert_eq!(s.w.order(&s.win), order, "{place:?} {position:?}");
            assert_eq!(members(&s), before, "{place:?} {position:?}");
            check_invariants(&s.w.state);
        }
    }
}

#[test]
fn new_tabs_opened_one_after_another_stay_in_the_folder_in_order() {
    let mut s = scene(
        Place::Folder,
        NewTabPosition::NextToCurrent,
        WindowKind::Main,
    );
    let start = index_of(&s, &s.current);
    let opened: Vec<TabId> = (0..3)
        .map(|i| {
            let tab = NewTab {
                url: Some(format!("https://new{i}.example/")),
                ..NewTab::by_command()
            };
            open(&mut s, tab)
        })
        .collect();
    assert_eq!(s.w.order(&s.win)[start + 1..start + 4], opened);
    assert_eq!(s.w.state.groups[&s.folders[0]].tab_ids.len(), 6);
}

#[test]
fn an_incognito_new_tab_joins_the_current_folder_too() {
    let mut s = scene(
        Place::Folder,
        NewTabPosition::NextToCurrent,
        WindowKind::Incognito,
    );
    let new = open(&mut s, NewTab::by_command());
    assert_joined(&s, &new, "incognito");
}

#[test]
fn a_folder_asked_for_by_name_wins_over_the_current_one() {
    let mut s = scene(
        Place::Folder,
        NewTabPosition::NextToCurrent,
        WindowKind::Main,
    );
    let loose = s.w.order(&s.win).last().cloned().expect("a loose tab");
    let asked = folder(&mut s.w, &[&loose], false);
    let current = s.current.clone();
    s.w.act(Action::ActivateTab { tab: current });
    let tab = NewTab {
        group: Some(asked.clone()),
        ..NewTab::by_command()
    };
    let new = open(&mut s, tab);
    assert_eq!(
        s.w.state.group_of(new.as_str()).map(|g| g.id.clone()),
        Some(asked)
    );
    assert!(!s.w.state.groups[&s.folders[0]].tab_ids.contains(&new));
}

#[test]
fn an_empty_tab_in_a_container_joins_the_current_folder_and_a_link_does_not() {
    for place in [Place::Folder, Place::PinnedFolder] {
        for (url, joined) in [(None, true), (Some("https://link.example/"), false)] {
            let mut s = scene(place, NewTabPosition::NextToCurrent, WindowKind::Main);
            let profile = s.w.default_profile();
            s.w.act(Action::OpenInContainer {
                profile,
                container: None,
                window: Some(s.win.clone()),
                url: url.map(str::to_owned),
                new_window: false,
            });
            let new = s.w.active(&s.win);
            assert_ne!(new, s.current);
            if joined {
                assert_joined(&s, &new, "container");
            } else {
                assert!(s.w.state.group_of(new.as_str()).is_none());
            }
            check_invariants(&s.w.state);
        }
    }
}

#[test]
fn cancelling_a_blank_tab_in_a_pinned_folder_restores_both_windows() {
    for place in [
        Place::PinnedFolder,
        Place::NestedPinnedFolder,
        Place::SplitInPinnedFolder,
    ] {
        let mut s = scene(place, NewTabPosition::NextToCurrent, WindowKind::Main);
        let other = s.w.open();
        let before = [s.w.order(&s.win), s.w.order(&other)];
        let new = open(&mut s, NewTab::by_command());
        assert_joined(&s, &new, "pinned");
        s.w.act(Action::CancelFreshTab {
            tab: new,
            previous: s.current.clone(),
        });
        assert_eq!(s.w.active(&s.win), s.current);
        assert_eq!([s.w.order(&s.win), s.w.order(&other)], before);
        check_invariants(&s.w.state);
    }
}

#[test]
fn a_page_opened_in_a_pinned_folder_keeps_its_place_when_closed() {
    let mut s = scene(
        Place::PinnedFolder,
        NewTabPosition::NextToCurrent,
        WindowKind::Main,
    );
    let new = open(
        &mut s,
        NewTab {
            url: Some("https://new.example/".into()),
            ..NewTab::by_command()
        },
    );
    assert_joined(&s, &new, "command bar");
    assert_eq!(
        s.w.state.tabs[&new].pinned_url.as_deref(),
        Some("https://new.example/")
    );
    s.w.close(&[&new]);
    assert_joined(&s, &new, "closed pin");
    assert!(s.w.state.tabs[&new].is_unloaded());
    check_invariants(&s.w.state);
}

#[test]
fn unpinning_the_folder_marks_the_new_tab_as_moved() {
    let mut s = scene(
        Place::PinnedFolder,
        NewTabPosition::NextToCurrent,
        WindowKind::Main,
    );
    let new = open(&mut s, NewTab::by_command());
    assert!(s.w.state.fresh_tab_untouched(new.as_str()));
    for pinned in [false, true] {
        s.w.act(Action::UpdateGroup {
            group: s.folders[0].clone(),
            patch: GroupPatch {
                pinned: Some(pinned),
                ..GroupPatch::default()
            },
        });
        assert!(!s.w.state.fresh_tab_untouched(new.as_str()));
        check_invariants(&s.w.state);
    }
}

#[test]
fn closing_two_blank_tabs_in_either_order_leaves_no_pinned_rows() {
    for newest_first in [true, false] {
        let mut s = scene(
            Place::PinnedFolder,
            NewTabPosition::NextToCurrent,
            WindowKind::Main,
        );
        let before = s.w.order(&s.win);
        let a = open(&mut s, NewTab::by_command());
        let b = open(&mut s, NewTab::by_command());
        let order = if newest_first { [b, a] } else { [a, b] };
        for tab in order {
            s.w.close(&[&tab]);
            assert!(!s.w.state.tabs.contains_key(&tab));
            check_invariants(&s.w.state);
        }
        assert_eq!(s.w.order(&s.win), before);
    }
}

#[test]
fn closing_the_last_blank_tab_does_not_park_it_with_the_folder() {
    for two_windows in [false, true] {
        let mut w = World::new();
        let win = w.open();
        let page = w.active(&win);
        w.act(Action::Navigate {
            tab: page.clone(),
            input: "https://page.example/".into(),
        });
        folder(&mut w, &[&page], true);
        let other = two_windows.then(|| {
            let id = w.open();
            let before = w.order(&id);
            (id, before)
        });
        w.set_setting("newTabPosition", NewTabPosition::NextToCurrent);
        let blank = w
            .act(Action::NewTab {
                window: win.clone(),
                tab: NewTab::by_command(),
            })
            .tab
            .unwrap();
        w.close(&[&page]);
        assert_eq!(w.active(&win), blank);
        w.act(Action::CloseTabs {
            tabs: vec![blank],
            last_closes_window: true,
        });
        assert!(!w.state.windows.contains_key(&win));
        if let Some((window, before)) = other {
            assert_eq!(w.order(&window), before);
            check_invariants(&w.state);
            w.act(Action::CloseWindow { window });
        }
        let reopened = w.open();
        let restored = w
            .state
            .groups
            .values()
            .find(|g| g.window_id == reopened && g.pinned)
            .unwrap();
        assert_eq!(restored.tab_ids.len(), 1);
        assert_eq!(
            w.state.tabs[&restored.tab_ids[0]].url,
            "https://page.example/"
        );
        check_invariants(&w.state);
    }
}

#[test]
fn closing_either_side_of_a_mirrored_blank_keeps_the_other_windows_open_page() {
    for close_copy in [true, false] {
        let mut s = scene(
            Place::PinnedFolder,
            NewTabPosition::NextToCurrent,
            WindowKind::Main,
        );
        let other = s.w.open();
        let before = s.w.order(&other);
        let blank = open(&mut s, NewTab::by_command());
        let copy =
            s.w.order(&other)
                .into_iter()
                .find(|id| !before.contains(id))
                .unwrap();
        if close_copy {
            s.w.close(&[&copy]);
            assert_eq!(s.w.order(&other), before);
            assert_eq!(s.w.active(&s.win), blank);
        } else {
            s.w.act(Action::ActivateTab { tab: copy.clone() });
            s.w.act(Action::Navigate {
                tab: copy.clone(),
                input: "https://copy.example/".into(),
            });
            s.w.act(Action::CloseWindow { window: s.win });
            assert_eq!(s.w.active(&other), copy);
            assert_eq!(s.w.state.tabs[&copy].url, "https://copy.example/");
            assert!(s.w.state.in_pinned_container(copy.as_str()));
        }
        check_invariants(&s.w.state);
    }
}
