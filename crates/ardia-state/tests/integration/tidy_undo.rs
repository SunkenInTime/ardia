use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, GroupPatch, PageUpdate};
use ardia_state::groups::leave_groups;
use ardia_state::model::{Orientation, TabPin};
use ardia_state::tidy::{Tidied, TidyScope, can_undo_tidy, tidied_in, tidy_plan_in};
use ardia_state::{BrowserState, GroupId, TabId, WindowId};

#[test]
fn undoing_tidy_pins_takes_a_pin_out_of_every_folder_around_it() {
    let mut w = World::new();
    let window = w.open();
    let urls = [
        "https://x.com/1",
        "https://github.com/a",
        "https://github.com/b",
        "https://github.com/c",
    ];
    let ids: Vec<TabId> = urls.iter().map(|url| w.open_tab(&window, url)).collect();
    for id in &ids {
        w.set_pin(id, Some(TabPin::Row));
    }
    for (tabs, name) in [(&ids[..3], "Work"), (&ids[1..3], "Code")] {
        w.act(Action::CreateGroup {
            tabs: tabs.to_vec(),
            name: name.into(),
        });
    }
    let before = w.state.clone();
    let folders = |state: &ardia_state::BrowserState| -> Vec<(String, Vec<TabId>)> {
        state
            .groups
            .values()
            .map(|g| (g.name.clone(), g.tab_ids.clone()))
            .collect()
    };
    let plan = tidy_plan_in(&w.state, window.as_str(), None, TidyScope::Pins).expect("a plan");
    let tidied = tidied_in(&w.state, window.as_str(), &plan, TidyScope::Pins).expect("a record");
    w.act(Action::TidyPins {
        window: window.clone(),
    });
    check_invariants(&w.state);
    let filed = w.state.group_of(ids[3].as_str()).expect("filed");
    assert_eq!(filed.name, "Code");

    w.act(Action::UntidyTabs { tidied });
    check_invariants(&w.state);
    assert!(w.state.group_of(ids[3].as_str()).is_none());
    assert_eq!(w.state.tabs[&ids[3]].pin, Some(TabPin::Row));
    assert_eq!(folders(&w.state), folders(&before));
    assert_eq!(
        w.state.windows[&window].tab_ids,
        before.windows[&window].tab_ids
    );
}

const FIRST: &str = "https://site.test/first";
const SECOND: &str = "https://site.test/second";
const FILED: &str = "https://site.test/filed";
const ELSEWHERE: &str = "https://elsewhere.test/";

struct Scene {
    world: World,
    window: WindowId,
    tabs: [TabId; 2],
    beside: Option<TabId>,
    folder: GroupId,
    group: GroupId,
    scope: TidyScope,
    tidied: Tidied,
}

fn grouped(w: &mut World, tab: &TabId, name: &str, pinned: bool) -> GroupId {
    w.act(Action::GroupTabs {
        tabs: vec![tab.clone()],
        name: name.into(),
        pinned,
    })
    .group
    .expect("a group")
}

fn scene(scope: TidyScope, joins: bool, twin: bool) -> Scene {
    let mut w = World::new();
    let window = w.open();
    let pins = scope == TidyScope::Pins;
    let kept = w.open_tab(&window, "https://folder.test/");
    let folder = grouped(&mut w, &kept, "Folder", true);
    let loose = w.open_tab(&window, "https://group.test/");
    let group = grouped(&mut w, &loose, "Group", false);
    let beside = joins.then(|| {
        let tab = w.open_tab(&window, FILED);
        grouped(&mut w, &tab, "Site", pins);
        tab
    });
    let tabs = [FIRST, SECOND].map(|url| w.open_tab(&window, url));
    let twin = twin.then(|| w.open_tab(&window, FIRST));
    if pins {
        for tab in tabs.iter().chain(&twin) {
            w.set_pin(tab, Some(TabPin::Row));
        }
    }
    let plan = tidy_plan_in(&w.state, window.as_str(), None, scope).expect("a plan");
    let tidied = tidied_in(&w.state, window.as_str(), &plan, scope).expect("a record");
    assert_eq!(tidied.closed, twin.into_iter().collect::<Vec<_>>());
    assert!(tabs.iter().all(|tab| tidied.moved.contains(tab)));
    w.act(match scope {
        TidyScope::Pins => Action::TidyPins {
            window: window.clone(),
        },
        TidyScope::Tabs => Action::TidyTabs {
            window: window.clone(),
            profile: None,
        },
    });
    Scene {
        world: w,
        window,
        tabs,
        beside,
        folder,
        group,
        scope,
        tidied,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    RemovedElsewhere,
    GoneElsewhere,
    MovedToFolderElsewhere,
    PinnedElsewhere,
    Unpinned,
    Pinned,
    TopApp,
    LeftItsGroup,
    IntoFolder,
    IntoGroup,
    GroupPinned,
    GroupUnpinned,
    Ungrouped,
    Closed,
    NewAddress,
    Navigated,
    SplitWithNeighbor,
    NewTab,
}

const CHANGES: [Change; 18] = [
    Change::RemovedElsewhere,
    Change::GoneElsewhere,
    Change::MovedToFolderElsewhere,
    Change::PinnedElsewhere,
    Change::Unpinned,
    Change::Pinned,
    Change::TopApp,
    Change::LeftItsGroup,
    Change::IntoFolder,
    Change::IntoGroup,
    Change::GroupPinned,
    Change::GroupUnpinned,
    Change::Ungrouped,
    Change::Closed,
    Change::NewAddress,
    Change::Navigated,
    Change::SplitWithNeighbor,
    Change::NewTab,
];

fn synced_pin(state: &mut BrowserState, tab: &TabId, home: Option<&str>, pin: Option<TabPin>) {
    if let Some(t) = Arc::make_mut(&mut state.tabs).get_mut(tab) {
        let t = Arc::make_mut(t);
        t.pin = pin;
        t.pinned_url = home.map(str::to_owned);
    }
    let gone = HashSet::from([tab.clone()]);
    state.groups = Arc::new(leave_groups(&state.groups, &gone));
}

fn change(scene: &mut Scene, change: Change, at: usize) {
    let tab = scene.tabs[at].clone();
    let home = [FIRST, SECOND][at];
    let w = &mut scene.world;
    let its_group = w.state.group_of(tab.as_str()).map(|g| g.id.clone());
    let into = |group: &GroupId| {
        Some(Action::DropIntoGroup {
            group: group.clone(),
            tabs: vec![tab.clone()],
        })
    };
    let group_pinned = |pinned| {
        its_group.clone().map(|group| Action::UpdateGroup {
            group,
            patch: GroupPatch {
                pinned: Some(pinned),
                ..GroupPatch::default()
            },
        })
    };
    let pinned_as = |pin| {
        Some(Action::SetPin {
            tab: tab.clone(),
            pin,
        })
    };
    let action = match change {
        Change::RemovedElsewhere => {
            synced_pin(&mut w.state, &tab, None, None);
            None
        }
        Change::PinnedElsewhere => {
            synced_pin(&mut w.state, &tab, Some(home), Some(TabPin::Row));
            None
        }
        Change::MovedToFolderElsewhere => {
            synced_pin(&mut w.state, &tab, Some(home), None);
            let groups = Arc::make_mut(&mut w.state.groups);
            if let Some(folder) = groups.get_mut(&scene.folder)
                && w.state.tabs.contains_key(&tab)
            {
                Arc::make_mut(folder).tab_ids.push(tab.clone());
            }
            None
        }
        Change::GoneElsewhere => Some(Action::CloseTabsClosedElsewhere {
            tabs: vec![tab.clone()],
        }),
        Change::Unpinned => pinned_as(None),
        Change::Pinned => pinned_as(Some(TabPin::Row)),
        Change::TopApp => pinned_as(Some(TabPin::TILE)),
        Change::LeftItsGroup => Some(Action::RemoveFromGroups {
            tabs: vec![tab.clone()],
        }),
        Change::IntoFolder => into(&scene.folder),
        Change::IntoGroup => into(&scene.group),
        Change::GroupPinned => group_pinned(true),
        Change::GroupUnpinned => group_pinned(false),
        Change::Ungrouped => its_group.map(|group| Action::Ungroup { group }),
        Change::Closed => Some(Action::CloseTabs {
            tabs: vec![tab.clone()],
            last_closes_window: false,
        }),
        Change::NewAddress => Some(Action::SetPinnedUrl {
            tab: tab.clone(),
            url: Some(ELSEWHERE.into()),
        }),
        Change::Navigated => Some(Action::UpdatePage {
            tab: tab.clone(),
            update: PageUpdate {
                url: Some(ELSEWHERE.into()),
                ..PageUpdate::default()
            },
        }),
        Change::SplitWithNeighbor => {
            let other = scene.beside.as_ref().unwrap_or(&scene.tabs[1 - at]);
            Some(Action::SplitTabs {
                tabs: vec![tab.clone(), other.clone()],
                orientation: Orientation::Horizontal,
            })
        }
        Change::NewTab => {
            w.open_tab(&scene.window, ELSEWHERE);
            None
        }
    };
    if let Some(action) = action {
        let _ = w.try_act(action);
    }
}

fn pins(state: &BrowserState) -> BTreeMap<String, String> {
    state
        .tabs
        .values()
        .filter(|tab| state.in_pinned_container(tab.id.as_str()))
        .map(|tab| (tab.id.to_string(), tab.pin_home().to_owned()))
        .collect()
}

fn undo_keeps_every_pin(scene: &mut Scene, tidy: &BrowserState, case: &str) -> bool {
    let w = &mut scene.world;
    let before = pins(&w.state);
    let own_pin = |tab: &TabId| w.state.tabs.get(tab).is_some_and(|tab| tab.pin.is_some());
    let offered = can_undo_tidy(&w.state, &scene.tidied);
    if before == pins(tidy) && !scene.tidied.moved.iter().any(own_pin) {
        assert!(offered, "{case}: Undo left though no pin changed");
    }
    let undone = w.try_act(Action::UntidyTabs {
        tidied: scene.tidied.clone(),
    });
    assert_eq!(undone.is_ok(), offered, "{case}");
    let after = pins(&w.state);
    let pages: BTreeSet<&String> = before.values().collect();
    for (tab, home) in &after {
        let was = before.get(tab);
        assert!(was.is_none_or(|was| was == home), "{case}: {home} moved");
        assert!(pages.contains(home), "{case}: {home} is pinned again");
        let made = !tidy.tabs.contains_key(tab.as_str());
        assert!(was.is_some() || made, "{case}: {home} became a pin");
    }
    for (tab, home) in &before {
        assert!(after.contains_key(tab), "{case}: {home} is no longer a pin");
    }
    offered
}

#[test]
fn undoing_tidy_never_pins_or_unpins_a_page_whatever_changed_since() {
    let steps: Vec<(Change, usize)> = CHANGES
        .into_iter()
        .flat_map(|change| [(change, 0), (change, 1)])
        .collect();
    let mut walks: Vec<Vec<(Change, usize)>> = vec![Vec::new()];
    walks.extend(steps.iter().map(|step| vec![*step]));
    walks.extend(
        steps
            .iter()
            .flat_map(|one| steps.iter().map(move |two| vec![*one, *two])),
    );
    let scenes = [
        (TidyScope::Tabs, false, false),
        (TidyScope::Tabs, true, false),
        (TidyScope::Pins, false, false),
        (TidyScope::Pins, true, false),
        (TidyScope::Pins, false, true),
        (TidyScope::Pins, true, true),
    ];
    for (scope, joins, twin) in scenes {
        let (mut offered, mut refused) = (0, 0);
        for walk in &walks {
            let mut scene = scene(scope, joins, twin);
            let tidy = scene.world.state.clone();
            for (step, at) in walk {
                change(&mut scene, *step, *at);
            }
            let case = format!("{:?}, joins {joins}, twin {twin}, {walk:?}", scene.scope);
            if undo_keeps_every_pin(&mut scene, &tidy, &case) {
                offered += 1;
            } else {
                refused += 1;
            }
        }
        assert!(offered > 50 && refused > 50, "{offered} and {refused}");
    }
}
