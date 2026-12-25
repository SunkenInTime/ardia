use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, GroupPatch, NewTab, PageUpdate};
use ardia_state::ids::{GroupId, TabId, WindowId};
use ardia_state::model::TabPin;
use ardia_state::settings::NewTabPosition;

fn blank_tab(w: &mut World, window: &WindowId) -> TabId {
    w.act(Action::NewTab {
        window: window.clone(),
        tab: NewTab::default(),
    })
    .tab
    .expect("a blank tab")
}

fn page_then_blank() -> (World, WindowId, TabId, TabId) {
    let mut w = World::new();
    let window = w.open();
    let page = w.open_tab(&window, "https://page.test/");
    let blank = blank_tab(&mut w, &window);
    assert_eq!(w.active(&window), blank);
    (w, window, page, blank)
}

fn cancel(w: &mut World, tab: &TabId, previous: &TabId) -> bool {
    w.try_act(Action::CancelFreshTab {
        tab: tab.clone(),
        previous: previous.clone(),
    })
    .is_ok()
}

fn profile_tabs(w: &World, window: &WindowId) -> Vec<TabId> {
    let profile = w
        .state
        .window(window.as_str())
        .map(|win| win.profile_id.clone())
        .expect("the window");
    w.state
        .view_tabs(window.as_str(), Some(&profile))
        .iter()
        .map(|tab| tab.id.clone())
        .collect()
}

#[test]
fn cancelling_a_fresh_blank_tab_goes_back_and_leaves_no_recently_closed_entry() {
    let (mut w, window, page, blank) = page_then_blank();
    let closed_before = w.state.closed.tabs.len();
    assert!(cancel(&mut w, &blank, &page));
    assert!(w.state.tab(blank.as_str()).is_none());
    assert_eq!(w.active(&window), page);
    assert_eq!(w.state.closed.tabs.len(), closed_before);
    check_invariants(&w.state);
}

#[test]
fn a_blank_tab_that_navigated_before_the_cancel_ran_is_kept() {
    let (mut w, window, page, blank) = page_then_blank();
    w.act(Action::Navigate {
        tab: blank.clone(),
        input: "https://typed.test/".into(),
    });
    assert!(!cancel(&mut w, &blank, &page));
    assert!(w.state.tab(blank.as_str()).is_some());
    assert_eq!(w.active(&window), blank);
    check_invariants(&w.state);
}

#[test]
fn a_blank_tab_whose_engine_committed_a_page_is_kept() {
    let (mut w, window, page, blank) = page_then_blank();
    w.act(Action::UpdatePage {
        tab: blank.clone(),
        update: PageUpdate {
            url: Some("https://committed.test/".into()),
            ..PageUpdate::default()
        },
    });
    assert!(!cancel(&mut w, &blank, &page));
    assert!(w.state.tab(blank.as_str()).is_some());
    assert_eq!(w.active(&window), blank);
}

#[test]
fn a_blank_tab_with_history_is_kept() {
    let (mut w, _, page, blank) = page_then_blank();
    w.act(Action::UpdatePage {
        tab: blank.clone(),
        update: PageUpdate {
            can_go_back: Some(true),
            ..PageUpdate::default()
        },
    });
    assert!(!cancel(&mut w, &blank, &page));
    assert!(w.state.tab(blank.as_str()).is_some());
}

#[test]
fn a_blank_tab_that_is_no_longer_in_front_is_kept() {
    let (mut w, window, page, blank) = page_then_blank();
    w.act(Action::ActivateTab { tab: page.clone() });
    assert!(!cancel(&mut w, &blank, &page));
    assert!(w.state.tab(blank.as_str()).is_some());
    assert_eq!(w.active(&window), page);
}

#[test]
fn a_blank_tab_put_in_a_group_is_kept() {
    let (mut w, _, page, blank) = page_then_blank();
    w.act(Action::CreateGroup {
        tabs: vec![blank.clone()],
        name: "Group".into(),
    });
    assert!(w.state.group_of(blank.as_str()).is_some());
    assert!(!cancel(&mut w, &blank, &page));
    assert!(w.state.tab(blank.as_str()).is_some());
}

#[test]
fn a_pinned_blank_tab_is_kept() {
    let (mut w, _, page, blank) = page_then_blank();
    w.set_pin(&blank, Some(TabPin::Row));
    assert!(!cancel(&mut w, &blank, &page));
    assert!(w.state.tab(blank.as_str()).is_some());
}

#[test]
fn a_previous_tab_that_moved_to_another_profile_is_not_gone_back_to() {
    let (mut w, window, page, blank) = page_then_blank();
    let other = w.create_profile("Work");
    w.act(Action::MoveTabsToProfile {
        tabs: vec![page.clone()],
        profile: other,
        before: None,
        background: true,
    });
    assert!(!cancel(&mut w, &blank, &page));
    assert!(w.state.tab(blank.as_str()).is_some());
    assert_eq!(w.active(&window), blank);
}

#[test]
fn a_previous_tab_that_closed_is_not_gone_back_to() {
    let (mut w, _, page, blank) = page_then_blank();
    w.act(Action::ForgetTabs {
        tabs: vec![page.clone()],
    });
    assert!(!cancel(&mut w, &blank, &page));
    assert!(w.state.tab(blank.as_str()).is_some());
}

#[test]
fn cancelling_back_to_a_top_app_opens_no_replacement_tab() {
    let mut w = World::new();
    let window = w.open();
    let top_app = w.active(&window);
    w.act(Action::Navigate {
        tab: top_app.clone(),
        input: "https://top-app.test/".into(),
    });
    w.set_pin(&top_app, Some(TabPin::TILE));
    assert_eq!(profile_tabs(&w, &window), vec![top_app.clone()]);
    let blank = blank_tab(&mut w, &window);
    assert!(cancel(&mut w, &blank, &top_app));
    assert_eq!(w.active(&window), top_app);
    assert_eq!(
        profile_tabs(&w, &window),
        vec![top_app.clone()],
        "no blank tab takes the cancelled one's place"
    );
    assert!(w.state.window(window.as_str()).is_some());
    check_invariants(&w.state);
}

#[test]
fn a_blank_tab_that_started_loading_is_kept() {
    let (mut w, window, page, blank) = page_then_blank();
    w.act(Action::UpdatePage {
        tab: blank.clone(),
        update: PageUpdate {
            loading: Some(true),
            ..PageUpdate::default()
        },
    });
    assert!(!cancel(&mut w, &blank, &page));
    assert!(w.state.tab(blank.as_str()).is_some());
    assert_eq!(w.active(&window), blank);
}

#[test]
fn a_peek_is_never_the_tab_to_go_back_to() {
    let (mut w, window, _, blank) = page_then_blank();
    let peek = w
        .act(Action::OpenPeek {
            window,
            url: "https://peek.test/".into(),
            source: Some(blank.clone()),
        })
        .tab
        .expect("a peek tab");
    assert!(w.state.tab(peek.as_str()).is_some_and(|t| t.live.peek));
    assert!(!cancel(&mut w, &blank, &peek));
    assert!(w.state.tab(blank.as_str()).is_some());
    assert!(w.state.tab(peek.as_str()).is_some());
    check_invariants(&w.state);
}

fn page_then_blank_in_folder() -> (World, WindowId, TabId, TabId, GroupId) {
    let mut w = World::new();
    let window = w.open();
    let page = w.open_tab(&window, "https://page.test/");
    let below = w.open_tab(&window, "https://below.test/");
    let folder = w
        .act(Action::GroupTabs {
            tabs: vec![page.clone(), below],
            name: "Folder".into(),
            pinned: false,
        })
        .group
        .expect("a folder");
    w.act(Action::ActivateTab { tab: page.clone() });
    w.set_setting("newTabPosition", NewTabPosition::NextToCurrent);
    let blank = w
        .act(Action::NewTab {
            window: window.clone(),
            tab: NewTab::by_command(),
        })
        .tab
        .expect("a blank tab");
    assert_eq!(
        w.state.group_of(blank.as_str()).map(|g| &g.id),
        Some(&folder)
    );
    (w, window, page, blank, folder)
}

#[test]
fn cancelling_a_tab_that_opened_in_a_folder_goes_back_and_leaves_the_folder() {
    let (mut w, window, page, blank, folder) = page_then_blank_in_folder();
    let members = w.state.groups[&folder].tab_ids.clone();
    assert!(cancel(&mut w, &blank, &page));
    assert!(w.state.tab(blank.as_str()).is_none());
    assert_eq!(w.active(&window), page);
    assert_eq!(
        w.state.groups[&folder].tab_ids,
        members
            .into_iter()
            .filter(|t| *t != blank)
            .collect::<Vec<_>>()
    );
    check_invariants(&w.state);
}

#[test]
fn a_tab_that_opened_in_a_folder_is_kept_once_it_was_moved_by_hand() {
    type Move = fn(&mut World, &TabId, &GroupId);
    let leave: Move = |w, blank, _| {
        w.act(Action::RemoveFromGroups {
            tabs: vec![blank.clone()],
        });
    };
    let moves: [(&str, Move); 6] = [
        ("moved out", leave),
        ("moved out and back in", |w, blank, folder| {
            w.act(Action::RemoveFromGroups {
                tabs: vec![blank.clone()],
            });
            w.act(Action::DropIntoGroup {
                group: folder.clone(),
                tabs: vec![blank.clone()],
            });
        }),
        ("put in another folder", |w, blank, _| {
            w.act(Action::GroupTabs {
                tabs: vec![blank.clone()],
                name: "Other".into(),
                pinned: false,
            });
        }),
        ("folder taken apart", |w, _, folder| {
            w.act(Action::Ungroup {
                group: folder.clone(),
            });
        }),
        ("folder pinned", |w, _, folder| {
            w.act(Action::UpdateGroup {
                group: folder.clone(),
                patch: GroupPatch {
                    pinned: Some(true),
                    ..GroupPatch::default()
                },
            });
        }),
        ("pinned", |w, blank, _| {
            w.set_pin(blank, Some(TabPin::Row));
        }),
    ];
    for (name, act) in moves {
        let (mut w, window, page, blank, folder) = page_then_blank_in_folder();
        act(&mut w, &blank, &folder);
        assert_eq!(w.active(&window), blank, "{name}");
        assert!(!cancel(&mut w, &blank, &page), "{name}");
        assert!(w.state.tab(blank.as_str()).is_some(), "{name}");
        check_invariants(&w.state);
    }
}

#[test]
fn changing_the_folder_itself_does_not_touch_the_tab_that_opened_in_it() {
    let (mut w, window, page, blank, folder) = page_then_blank_in_folder();
    w.act(Action::UpdateGroup {
        group: folder,
        patch: GroupPatch {
            name: Some("Renamed".into()),
            ..GroupPatch::default()
        },
    });
    assert!(cancel(&mut w, &blank, &page));
    assert_eq!(w.active(&window), page);
}
