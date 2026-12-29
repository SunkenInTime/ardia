use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, PageUpdate, ProfileLane};
use ardia_state::model::{Orientation, TabPin};
use ardia_state::splits::SplitSide;
use ardia_state::{GroupId, ProfileId, TabId, WindowId};

const HOME: &str = "https://docs.example/";
const AWAY: &str = "https://docs.example/chapter-2";

#[derive(Clone, Copy, Debug, PartialEq)]
enum From {
    TopApp,
    Row,
    Folder,
    NestedFolder,
}

#[derive(Clone, Copy, Debug)]
enum To {
    Folder,
    NestedFolder,
}

#[derive(Clone, Copy, Debug)]
enum Way {
    DropIntoGroup,
    MoveIntoFolder,
    AddToGroup,
    DropInProfile { elsewhere: bool },
    DropIntoSplit,
    SplitTabs,
    PutTabInPane,
}

fn folder(w: &mut World, tabs: Vec<TabId>) -> GroupId {
    w.act(Action::GroupTabs {
        tabs,
        name: String::new(),
        pinned: true,
    })
    .group
    .expect("a folder")
}

fn target(w: &mut World, window: &WindowId, to: To) -> GroupId {
    let tabs = ["https://one.example/", "https://two.example/"].map(|url| w.open_tab(window, url));
    let outer = folder(w, tabs.to_vec());
    match to {
        To::Folder => outer,
        To::NestedFolder => folder(w, vec![tabs[1].clone()]),
    }
}

fn pin_away(w: &mut World, window: &WindowId, from: From) -> TabId {
    let page = w.open_tab(window, HOME);
    let mate = w.open_tab(window, "https://mate.example/");
    match from {
        From::TopApp => {
            w.set_pin(&page, Some(TabPin::TILE));
        }
        From::Row => {
            w.set_pin(&page, Some(TabPin::Row));
        }
        From::Folder => {
            folder(w, vec![page.clone(), mate]);
        }
        From::NestedFolder => {
            folder(w, vec![page.clone(), mate]);
            folder(w, vec![page.clone()]);
        }
    }
    w.act(Action::UpdatePage {
        tab: page.clone(),
        update: PageUpdate {
            url: Some(AWAY.into()),
            ..PageUpdate::default()
        },
    });
    assert_eq!(w.state.tabs[&page].pinned_url.as_deref(), Some(HOME));
    page
}

fn show(w: &mut World, window: &WindowId, profile: &ProfileId) {
    w.act(Action::SwitchProfile {
        window: window.clone(),
        profile: profile.clone(),
    });
}

#[test]
fn a_pin_moved_into_a_folder_keeps_its_own_address_whatever_page_it_shows() {
    let mut wrong = Vec::new();
    for from in [From::TopApp, From::Row, From::Folder, From::NestedFolder] {
        for to in [To::Folder, To::NestedFolder] {
            for way in [
                Way::DropIntoGroup,
                Way::MoveIntoFolder,
                Way::AddToGroup,
                Way::DropInProfile { elsewhere: false },
                Way::DropInProfile { elsewhere: true },
                Way::DropIntoSplit,
                Way::SplitTabs,
                Way::PutTabInPane,
            ] {
                let splits = matches!(way, Way::DropIntoSplit | Way::SplitTabs | Way::PutTabInPane);
                if matches!((way, from), (Way::AddToGroup, From::TopApp | From::Row))
                    || (splits && from == From::TopApp)
                {
                    continue;
                }
                let mut w = World::new();
                let window = w.open();
                let here = w.default_profile();
                let there = w.create_profile("Work");
                let page = pin_away(&mut w, &window, from);
                let elsewhere = matches!(way, Way::DropInProfile { elsewhere: true });
                let profile = if elsewhere { &there } else { &here };
                show(&mut w, &window, profile);
                let group = target(&mut w, &window, to);
                let beside = w.state.groups[&group].tab_ids[0].clone();
                if matches!(way, Way::PutTabInPane) {
                    let pane = w.open_tab(&window, "https://pane.example/");
                    w.act(Action::SplitTabs {
                        tabs: vec![beside.clone(), pane],
                        orientation: Orientation::Horizontal,
                    });
                }
                let tabs = vec![page.clone()];
                w.act(match way {
                    Way::DropIntoGroup => Action::DropIntoGroup {
                        group: group.clone(),
                        tabs,
                    },
                    Way::MoveIntoFolder => Action::MoveIntoFolder {
                        tab: page,
                        group: group.clone(),
                        before: Some(beside),
                    },
                    Way::AddToGroup => Action::AddToGroup {
                        group: group.clone(),
                        tabs,
                    },
                    Way::DropIntoSplit => Action::DropIntoSplit {
                        tab: page,
                        anchor: beside,
                        side: SplitSide::Right,
                    },
                    Way::SplitTabs => Action::SplitTabs {
                        tabs: vec![beside, page],
                        orientation: Orientation::Horizontal,
                    },
                    Way::PutTabInPane => Action::PutTabInPane {
                        pane: beside,
                        tab: page,
                    },
                    Way::DropInProfile { .. } => Action::DropTabsInProfile {
                        tabs,
                        profile: profile.clone(),
                        before: None,
                        lane: ProfileLane::List(Some(group.clone())),
                    },
                });
                check_invariants(&w.state);
                let moved = w.state.groups[&group]
                    .tab_ids
                    .iter()
                    .map(|id| &w.state.tabs[id])
                    .find(|tab| tab.url == AWAY)
                    .unwrap_or_else(|| panic!("{from:?} to {to:?} by {way:?} arrived"));
                if moved.pinned_url.as_deref() != Some(HOME) {
                    wrong.push(format!(
                        "{from:?} to {to:?} by {way:?}: {:?}",
                        moved.pinned_url
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} lost: {wrong:#?}", wrong.len());
}
