use crate::common::{World, check_invariants};
use ardia_state::actions::Action;
use ardia_state::model::{Orientation, TabPin};
use ardia_state::splits::SplitSide;
use ardia_state::{TabId, WindowId};

const ROW: &str = "https://row.test/";
const INSIDE: &str = "https://inside.test/";
const PARTNER: &str = "https://partner.test/";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    NeverOpened,
    OpenHere,
    OpenElsewhere,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Leaves {
    ByClosingItsPartner,
    ForTheOtherWindow { index: usize },
}

fn copy_in(w: &World, window: &WindowId, tab: &TabId) -> TabId {
    w.order(window)
        .into_iter()
        .find(|id| w.state.tabs[id].pin_key() == tab.as_str())
        .expect("both windows list the pinned tab")
}

fn places(w: &World, window: &WindowId, url: &str) -> Vec<(bool, bool)> {
    w.order(window)
        .into_iter()
        .filter(|id| w.state.tabs[id].url == url)
        .map(|id| {
            let is_row = w.state.tabs[&id].pin.is_some();
            (is_row, w.state.group_of(id.as_str()).is_some())
        })
        .collect()
}

fn leaves_a_split(folder_tab: bool, replaces: bool, page: Page, leaves: Leaves) {
    let case = format!("folder tab: {folder_tab}, replaces: {replaces}, {page:?}, {leaves:?}");
    let mut w = World::new();
    let one = w.open();
    let row = w.open_tab(&one, ROW);
    w.set_pin(&row, Some(TabPin::Row));
    let inside = w.open_tab(&one, INSIDE);
    w.set_pin(&inside, Some(TabPin::Row));
    let more = w.open_tab(&one, "https://more.test/");
    w.set_pin(&more, Some(TabPin::Row));
    let folder = |w: &mut World| {
        let tabs = [&inside, &more].map(|tab| copy_in(w, &one, tab));
        w.act(Action::GroupTabs {
            tabs: tabs.to_vec(),
            name: "Docs".into(),
            pinned: true,
        });
    };
    if folder_tab {
        folder(&mut w);
    }
    w.open_tab(&one, "https://front.test/");
    if page == Page::NeverOpened {
        w.act(Action::SleepTabs {
            tabs: vec![row.clone(), inside.clone()],
        });
    }
    let two = w.open();
    let (moving, beside) = if folder_tab {
        (&inside, &row)
    } else {
        (&row, &inside)
    };
    if page == Page::OpenHere {
        let tab = copy_in(&w, &two, moving);
        w.act(Action::ActivateTab { tab });
    }
    let tab = copy_in(&w, &two, beside);
    w.act(Action::ActivateTab { tab });
    w.act(Action::OpenSplitPane {
        window: two.clone(),
        side: SplitSide::Right,
        url: Some(PARTNER.into()),
    });
    let partner = w.active(&two);
    assert_eq!(w.state.tabs[&partner].url, PARTNER, "{case}");
    if !folder_tab {
        folder(&mut w);
    }
    if page == Page::OpenElsewhere {
        let tab = copy_in(&w, &one, moving);
        w.act(Action::ActivateTab { tab });
    }
    let (pane, tab) = (copy_in(&w, &two, beside), copy_in(&w, &two, moving));
    w.act(if replaces {
        Action::PutTabInPane { pane, tab }
    } else {
        Action::DropIntoSplit {
            tab,
            anchor: pane,
            side: SplitSide::Left,
        }
    });
    let tab = copy_in(&w, &two, moving);
    assert!(w.state.split_of(tab.as_str()).is_some(), "{case}");

    if let Leaves::ForTheOtherWindow { index } = leaves {
        w.act(Action::MoveTab {
            tab,
            window: one.clone(),
            index,
        });
    } else {
        w.act(Action::ActivateTab {
            tab: partner.clone(),
        });
        w.act(Action::CloseTabs {
            tabs: vec![partner],
            last_closes_window: false,
        });
    }
    check_invariants(&w.state);
    if !replaces && leaves == Leaves::ByClosingItsPartner {
        return;
    }
    let url = if folder_tab { INSIDE } else { ROW };
    for window in [&one, &two] {
        assert_eq!(
            places(&w, window, url),
            [(!folder_tab, folder_tab)],
            "{case}, {window}"
        );
    }
}

#[test]
fn a_pinned_tab_that_leaves_a_split_is_back_in_its_place_in_every_window() {
    for folder_tab in [true, false] {
        for replaces in [true, false] {
            for page in [Page::NeverOpened, Page::OpenHere, Page::OpenElsewhere] {
                for leaves in [
                    Leaves::ByClosingItsPartner,
                    Leaves::ForTheOtherWindow { index: 0 },
                    Leaves::ForTheOtherWindow { index: usize::MAX },
                ] {
                    leaves_a_split(folder_tab, replaces, page, leaves);
                }
            }
        }
    }
}

#[test]
fn a_pinned_row_moved_out_of_a_folders_split_is_a_row_again_in_the_window_it_moves_to() {
    for index in [0, usize::MAX] {
        for leaves_alone in [true, false] {
            let mut w = World::new();
            let one = w.open();
            let app = w.open_tab(&one, "https://app.test/");
            w.set_pin(&app, Some(TabPin::TILE));
            let row = w.open_tab(&one, ROW);
            w.set_pin(&row, Some(TabPin::Row));
            let [inside, more] = [INSIDE, "https://more.test/"].map(|url| w.open_tab(&one, url));
            w.act(Action::GroupTabs {
                tabs: vec![inside.clone(), more],
                name: "Docs".into(),
                pinned: true,
            });
            w.open_tab(&one, "https://front.test/");
            let two = w.open();
            w.act(Action::SplitTabs {
                tabs: vec![inside, row.clone(), app],
                orientation: Orientation::Horizontal,
            });
            assert_eq!(places(&w, &one, ROW), [(false, true)]);
            assert_eq!(places(&w, &two, ROW), [(false, true)]);

            w.act(if leaves_alone {
                Action::MoveTab {
                    tab: row,
                    window: two.clone(),
                    index,
                }
            } else {
                Action::MoveTabs {
                    tabs: vec![row],
                    window: two.clone(),
                    before: None,
                }
            });
            check_invariants(&w.state);
            for window in [&one, &two] {
                assert_eq!(
                    places(&w, window, ROW),
                    [(true, false)],
                    "{index}, {window}"
                );
            }
        }
    }
}
