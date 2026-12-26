use crate::common;
use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, GroupPlace, PageUpdate};
use ardia_state::closed::MAX_CLOSED_TABS;
use ardia_state::groups;
use ardia_state::model::{Orientation, TabPin};
use ardia_state::tabs::PinnedFavicon;
use ardia_state::windows::WindowKind;
use ardia_state::{GroupId, IdGen, ProfileId, TabId, WindowId};
use std::collections::HashSet;
use std::sync::Arc;

#[test]
fn a_tab_moved_to_another_profile_keeps_its_page_and_lands_in_that_profile() {
    let mut w = World::new();
    let win = w.open();
    let tab = w.open_tab(&win, "https://a.test/");
    let home = w.default_profile();
    let work = w.create_profile("Work");
    w.act(Action::MoveTabsToProfile {
        tabs: vec![tab.clone()],
        profile: work.clone(),
        before: None,
        background: false,
    });
    assert_eq!(w.state.tabs[&tab].profile_id, work, "the tab keeps its id");
    let moved = w
        .state
        .tabs
        .values()
        .filter(|t| t.profile_id == work && t.url == "https://a.test/")
        .count();
    assert_eq!(moved, 1);
    assert_eq!(w.state.windows[&win].profile_id, work);
    assert!(
        !w.state
            .tabs
            .values()
            .any(|t| t.profile_id == home && t.url == "https://a.test/")
    );
    check_invariants(&w.state);
}

#[test]
fn moving_into_the_same_profile_changes_nothing() {
    let mut w = World::new();
    let win = w.open();
    let tab = w.open_tab(&win, "https://a.test/");
    let home = w.default_profile();
    w.act(Action::MoveTabsToProfile {
        tabs: vec![tab.clone()],
        profile: home,
        before: None,
        background: false,
    });
    assert!(w.state.tabs.contains_key(&tab));
}

fn work_profile(w: &mut World) -> ardia_state::ProfileId {
    w.create_profile("Work")
}

#[test]
fn a_moved_tab_keeps_its_place_creation_time_and_custom_title() {
    let mut w = World::new();
    let win = w.open();
    let a = w.open_tab(&win, "https://a.test/");
    let b = w.open_tab(&win, "https://b.test/");
    let c = w.open_tab(&win, "https://c.test/");
    w.act(Action::RenameTab {
        tab: b.clone(),
        title: Some("Bee".into()),
    });
    let created = w.state.tabs[&b].created_at;
    let work = work_profile(&mut w);
    let out = w.act(Action::MoveTabsToProfile {
        tabs: vec![b.clone()],
        profile: work.clone(),
        before: None,
        background: true,
    });
    assert_eq!(out.tab.as_ref(), Some(&b));
    let moved = &w.state.tabs[&b];
    assert_eq!(moved.profile_id, work);
    assert_eq!(moved.created_at, created);
    assert_eq!(moved.custom_title.as_deref(), Some("Bee"));
    assert!(moved.page.has_page());
    assert!(moved.live.engine_tab_id.is_none());
    let order = w.order(&win);
    assert!(order.contains(&a) && order.contains(&b) && order.contains(&c));
    check_invariants(&w.state);
}

#[test]
fn a_group_holding_groups_moves_with_its_tabs_nesting_and_split() {
    let mut w = World::new();
    let win = w.open();
    let a = w.open_tab(&win, "https://a.test/");
    let b = w.open_tab(&win, "https://b.test/");
    let c = w.open_tab(&win, "https://c.test/");
    let d = w.open_tab(&win, "https://d.test/");
    let home = w.default_profile();
    let outer = w
        .act(Action::GroupTabs {
            tabs: vec![a.clone(), b.clone()],
            name: "Outer".into(),
            pinned: false,
        })
        .group
        .expect("outer");
    let inner = w
        .act(Action::GroupTabs {
            tabs: vec![c.clone(), d.clone()],
            name: "Inner".into(),
            pinned: false,
        })
        .group
        .expect("inner");
    w.act(Action::MoveGroup {
        group: inner.clone(),
        before: None,
        pinned: false,
        parent: Some(outer.clone()),
    });
    assert_eq!(
        w.state.groups[&inner].parent_id.as_ref(),
        Some(&outer),
        "the inner group nests"
    );
    w.act(Action::SplitTabs {
        tabs: vec![c.clone(), d.clone()],
        orientation: Orientation::Horizontal,
    });
    assert!(w.state.split_of(c.as_str()).is_some());
    let work = work_profile(&mut w);
    w.act(Action::SwitchProfile {
        window: win.clone(),
        profile: home,
    });
    let out = w.act(Action::MoveGroupToProfile {
        group: outer.clone(),
        profile: work.clone(),
        background: true,
        place: None,
    });
    let root = out.group.expect("the moved group");
    for t in [&a, &b, &c, &d] {
        assert_eq!(w.state.tabs[t].profile_id, work, "{t} keeps its id");
    }
    assert!(!w.state.groups.contains_key(&outer));
    let moved = &w.state.groups[&root];
    assert_eq!(moved.profile_id, work);
    assert_eq!(moved.name, "Outer");
    assert!(moved.parent_id.is_none());
    for t in [&a, &b, &c, &d] {
        assert!(moved.tab_ids.contains(t));
    }
    let child = groups::descendants(&w.state.groups, root.as_str());
    assert_eq!(child.len(), 1, "the inner group moves inside it");
    let child = &w.state.groups[&child[0]];
    assert_eq!(child.name, "Inner");
    assert_eq!(child.profile_id, work);
    assert_eq!(child.tab_ids, vec![c.clone(), d.clone()]);
    let split = w.state.split_of(c.as_str()).expect("the split comes back");
    assert!(split.tab_ids().contains(&d));
    check_invariants(&w.state);
}

fn profile_order(
    w: &World,
    win: &ardia_state::WindowId,
    profile: &ardia_state::ProfileId,
) -> Vec<ardia_state::TabId> {
    w.order(win)
        .into_iter()
        .filter(|t| &w.state.tabs[t].profile_id == profile)
        .collect()
}

#[test]
fn a_group_moved_to_another_profile_lands_in_the_slot_and_lane_it_was_dropped_on() {
    let mut w = World::new();
    let win = w.open();
    let a = w.open_tab(&win, "https://a.test/");
    let b = w.open_tab(&win, "https://b.test/");
    let c = w.open_tab(&win, "https://c.test/");
    let d = w.open_tab(&win, "https://d.test/");
    let home = w.default_profile();
    let listed = w
        .act(Action::GroupTabs {
            tabs: vec![a.clone(), b.clone()],
            name: "Listed".into(),
            pinned: false,
        })
        .group
        .expect("listed");
    let pinned = w
        .act(Action::GroupTabs {
            tabs: vec![c.clone(), d.clone()],
            name: "Pinned".into(),
            pinned: true,
        })
        .group
        .expect("pinned");
    let work = work_profile(&mut w);
    w.act(Action::SwitchProfile {
        window: win.clone(),
        profile: work.clone(),
    });
    let w1 = w.open_tab(&win, "https://w1.test/");
    let w2 = w.open_tab(&win, "https://w2.test/");
    let w3 = w.open_tab(&win, "https://w3.test/");
    w.act(Action::SwitchProfile {
        window: win.clone(),
        profile: home,
    });
    let listed = w
        .act(Action::MoveGroupToProfile {
            group: listed,
            profile: work.clone(),
            background: true,
            place: Some(GroupPlace {
                before: Some(w3),
                pinned: true,
                parent: None,
            }),
        })
        .group
        .expect("the moved group");
    assert!(
        w.state.groups[&listed].pinned,
        "an unpinned group dropped in the pinned lane pins"
    );
    let order = profile_order(&w, &win, &work);
    let at = order.iter().position(|t| *t == a).expect("a moved");
    assert_eq!(order[at..at + 2], [a, b]);
    let pinned = w
        .act(Action::MoveGroupToProfile {
            group: pinned,
            profile: work.clone(),
            background: true,
            place: Some(GroupPlace {
                before: Some(w2.clone()),
                pinned: false,
                parent: None,
            }),
        })
        .group
        .expect("the moved group");
    assert!(
        !w.state.groups[&pinned].pinned,
        "a pinned group dropped in the list unpins"
    );
    let order = profile_order(&w, &win, &work);
    let at = order.iter().position(|t| *t == w1).expect("w1");
    assert_eq!(
        order[at..at + 4],
        [w1, c, d, w2],
        "the pinned group lands between w1 and w2: {order:?}"
    );
    check_invariants(&w.state);
}

#[test]
fn dropping_a_tab_on_an_unvisited_profile_brings_back_its_parked_pins() {
    let mut w = World::new();
    let work = work_profile(&mut w);
    let personal = w.default_profile();
    let first = w.open();
    w.act(Action::SwitchProfile {
        window: first.clone(),
        profile: work.clone(),
    });
    let pinned = w.open_tab(&first, "https://pinned.work/");
    w.set_pin(&pinned, Some(ardia_state::model::TabPin::Row));
    w.act(Action::SwitchProfile {
        window: first.clone(),
        profile: personal,
    });
    let second = w.open();
    w.act(Action::CloseWindow { window: first });
    assert!(
        w.state.persisted.parked_pins.contains_key(&work),
        "the work pins are parked"
    );
    let dragged = w.open_tab(&second, "https://dragged.com/");
    w.act(Action::MoveTabsToProfile {
        tabs: vec![dragged.clone()],
        profile: work.clone(),
        before: None,
        background: false,
    });
    assert_eq!(w.state.tabs[&dragged].profile_id, work);
    assert!(!w.state.persisted.parked_pins.contains_key(&work));
    let pins: Vec<String> = w.state.windows[&second]
        .tab_ids
        .iter()
        .map(|t| &w.state.tabs[t])
        .filter(|t| t.profile_id == work && t.pin.is_some())
        .map(|t| t.url.clone())
        .collect();
    assert_eq!(pins, ["https://pinned.work/"]);
    check_invariants(&w.state);
}

struct Spaces {
    w: World,
    win: ardia_state::WindowId,
    work: ardia_state::ProfileId,
    ids: std::collections::HashMap<&'static str, ardia_state::TabId>,
}

fn spaces() -> Spaces {
    let mut w = World::new();
    let work = work_profile(&mut w);
    let home = w.default_profile();
    let win = w.open();
    let mut ids = std::collections::HashMap::new();
    for h in ["a", "b", "c", "d"] {
        ids.insert(h, w.open_tab(&win, &format!("https://{h}.test/")));
    }
    w.act(Action::SwitchProfile {
        window: win.clone(),
        profile: work.clone(),
    });
    for h in ["x", "y", "z"] {
        ids.insert(h, w.open_tab(&win, &format!("https://{h}.test/")));
    }
    w.act(Action::SwitchProfile {
        window: win.clone(),
        profile: home,
    });
    Spaces { w, win, work, ids }
}

fn hosts(w: &World, win: &ardia_state::WindowId, profile: &ardia_state::ProfileId) -> Vec<String> {
    w.state
        .view_tabs(win.as_str(), Some(profile))
        .iter()
        .filter_map(|t| {
            t.url
                .strip_prefix("https://")
                .and_then(|u| u.strip_suffix(".test/"))
                .map(str::to_owned)
        })
        .collect()
}

#[test]
fn an_end_drop_into_another_profiles_list_lands_after_its_tabs() {
    let Spaces {
        mut w,
        win,
        work,
        ids,
    } = spaces();
    w.act(Action::DropTabsInProfile {
        tabs: vec![ids["b"].clone()],
        profile: work.clone(),
        before: None,
        lane: ardia_state::actions::ProfileLane::List(None),
    });
    assert_eq!(hosts(&w, &win, &work), ["x", "y", "z", "b"]);
    w.act(Action::DropTabsInProfile {
        tabs: vec![ids["x"].clone()],
        profile: work.clone(),
        before: None,
        lane: ardia_state::actions::ProfileLane::List(None),
    });
    assert_eq!(hosts(&w, &win, &work), ["y", "z", "b", "x"]);
    assert_eq!(w.active(&win), ids["x"]);
    check_invariants(&w.state);
}

#[test]
fn an_end_drop_on_another_profiles_group_header_joins_the_group_last() {
    let Spaces {
        mut w,
        win,
        work,
        ids,
    } = spaces();
    let group = w
        .act(Action::GroupTabs {
            tabs: vec![ids["x"].clone(), ids["y"].clone()],
            name: "W".into(),
            pinned: false,
        })
        .group
        .expect("a group");
    w.act(Action::UpdateGroup {
        group: group.clone(),
        patch: ardia_state::actions::GroupPatch {
            collapsed: Some(true),
            ..Default::default()
        },
    });
    w.act(Action::DropTabsInProfile {
        tabs: vec![ids["a"].clone()],
        profile: work.clone(),
        before: None,
        lane: ardia_state::actions::ProfileLane::List(Some(group.clone())),
    });
    assert_eq!(w.state.tabs[&ids["a"]].profile_id, work);
    assert_eq!(
        w.state.groups[&group].tab_ids,
        [ids["x"].clone(), ids["y"].clone(), ids["a"].clone()]
    );
    assert_eq!(hosts(&w, &win, &work), ["x", "y", "a", "z"]);
    check_invariants(&w.state);
}

#[test]
fn an_end_drop_into_another_profiles_pinned_rows_lands_after_its_rows() {
    let Spaces {
        mut w,
        win,
        work,
        ids,
    } = spaces();
    w.set_pin(&ids["x"], Some(ardia_state::model::TabPin::Row));
    w.set_pin(&ids["y"], Some(ardia_state::model::TabPin::Row));
    w.act(Action::DropTabsInProfile {
        tabs: vec![ids["c"].clone()],
        profile: work.clone(),
        before: None,
        lane: ardia_state::actions::ProfileLane::Row,
    });
    assert_eq!(hosts(&w, &win, &work), ["x", "y", "c", "z"]);
    assert!(
        w.state.tabs[&ids["c"]]
            .pin
            .as_ref()
            .is_some_and(ardia_state::model::TabPin::is_row)
    );
    check_invariants(&w.state);
}

fn sharing_spaces() -> (World, ardia_state::WindowId, ardia_state::ProfileId) {
    let mut s = World::new().state;
    let work = ardia_state::ProfileId::new("work");
    let mut p = ardia_state::profiles::Profile::new(
        work.clone(),
        "Work",
        ardia_theme::ProfileColor::Plum,
        0,
    );
    p.share_top_apps = true;
    p.data_id = Some(ardia_state::ProfileId::default_profile().to_string());
    std::sync::Arc::make_mut(&mut s.profiles).insert(work.clone(), std::sync::Arc::new(p));
    std::sync::Arc::make_mut(&mut s.profile_order).push(work.clone());
    let mut w = World::from_state(s);
    w.act(Action::UpdateProfile {
        profile: ardia_state::ProfileId::default_profile(),
        patch: ardia_state::actions::ProfilePatch {
            share_top_apps: Some(true),
            ..Default::default()
        },
    });
    let win = w.open();
    (w, win, work)
}

fn mail_tiles(
    w: &World,
    win: &ardia_state::WindowId,
    profile: &ardia_state::ProfileId,
) -> Vec<ardia_state::TabId> {
    w.state
        .view_tabs(win.as_str(), Some(profile))
        .iter()
        .filter(|t| {
            t.pin
                .as_ref()
                .is_some_and(ardia_state::model::TabPin::is_tile)
                && t.pinned_url.as_deref().unwrap_or(&t.url) == "https://mail.test/"
        })
        .map(|t| t.id.clone())
        .collect()
}

#[test]
fn a_shared_top_app_dropped_in_another_profile_takes_that_profiles_copy() {
    let (mut w, win, work) = sharing_spaces();
    let home = w.default_profile();
    let first_mail = w.open_tab(&win, "https://mail.test/");
    w.open_tab(&win, "https://a.test/");
    w.set_pin(&first_mail, Some(ardia_state::model::TabPin::TILE));
    w.act(Action::SwitchProfile {
        window: win.clone(),
        profile: work.clone(),
    });
    w.act(Action::SwitchProfile {
        window: win.clone(),
        profile: home.clone(),
    });
    let copies = mail_tiles(&w, &win, &work);
    assert_eq!(copies.len(), 1, "the work profile has its own copy");
    let copy = copies[0].clone();
    let mail = mail_tiles(&w, &win, &home)[0].clone();
    assert_ne!(copy, mail);
    w.act(Action::DropTabsInProfile {
        tabs: vec![mail.clone()],
        profile: work.clone(),
        before: None,
        lane: ardia_state::actions::ProfileLane::Tile,
    });
    assert_eq!(
        w.state.tabs[&mail].profile_id, home,
        "the dragged tile stays home"
    );
    assert_eq!(mail_tiles(&w, &win, &work), std::slice::from_ref(&copy));
    assert_eq!(mail_tiles(&w, &win, &home), std::slice::from_ref(&mail));
    assert_eq!(w.active(&win), copy);
    check_invariants(&w.state);
}

#[test]
fn a_shared_top_app_dropped_in_another_profiles_rows_turns_its_copy_into_a_row() {
    let (mut w, win, work) = sharing_spaces();
    let home = w.default_profile();
    let first_mail = w.open_tab(&win, "https://mail.test/");
    w.open_tab(&win, "https://a.test/");
    w.set_pin(&first_mail, Some(ardia_state::model::TabPin::TILE));
    w.act(Action::SwitchProfile {
        window: win.clone(),
        profile: work.clone(),
    });
    w.act(Action::SwitchProfile {
        window: win.clone(),
        profile: home.clone(),
    });
    let copy = mail_tiles(&w, &win, &work)[0].clone();
    let mail = mail_tiles(&w, &win, &home)[0].clone();
    w.act(Action::DropTabsInProfile {
        tabs: vec![mail.clone()],
        profile: work.clone(),
        before: None,
        lane: ardia_state::actions::ProfileLane::Row,
    });
    assert!(
        w.state.tabs.get(&mail).is_none_or(|t| t.profile_id == home),
        "the dragged tile never moves into the other profile"
    );
    let work_mail = w
        .state
        .view_tabs(win.as_str(), Some(&work))
        .iter()
        .filter(|t| t.pinned_url.as_deref().unwrap_or(&t.url) == "https://mail.test/")
        .count();
    assert_eq!(work_mail, 1, "the work profile keeps one mail tab");
    assert!(
        w.state.tabs[&copy]
            .pin
            .as_ref()
            .is_some_and(ardia_state::model::TabPin::is_row),
        "the copy became a pinned row"
    );
    assert_eq!(w.active(&win), copy);
    check_invariants(&w.state);
}

fn hydrated_with(w: &World, key: &str, order: serde_json::Value) -> (World, usize) {
    let mut doc = match w.state.to_session_value() {
        serde_json::Value::Object(doc) => doc,
        other => panic!("session is not an object: {other}"),
    };
    doc.insert(key.into(), order);
    let (data, dropped) = ardia_state::persistence::session::session_from_doc(
        doc,
        ardia_state::persistence::session::LoadOptions::default(),
    );
    let (state, repaired) = ardia_state::state::BrowserState::hydrate(data, common::T0);
    (World::from_state(state), dropped + repaired)
}

fn hydrated_with_order(w: &World, order: serde_json::Value) -> World {
    hydrated_with(w, "profileOrder", order).0
}

#[test]
fn repeated_and_unknown_ids_in_saved_orders_are_counted_as_repairs() {
    let mut w = World::new();
    let first = w.open();
    let second = w.open();
    let home = w.default_profile();
    let (_, repaired) = hydrated_with(
        &w,
        "profileOrder",
        serde_json::json!([home.as_str(), "gone", home.as_str(), home.as_str()]),
    );
    assert_eq!(repaired, 3);
    let (loaded, repaired) = hydrated_with(
        &w,
        "windowOrder",
        serde_json::json!([
            first.as_str(),
            second.as_str(),
            first.as_str(),
            "gone-window",
            second.as_str()
        ]),
    );
    assert_eq!(repaired, 3, "two repeats and one id with no window");
    assert_eq!(loaded.state.window_order.as_slice(), &[first, second]);
    assert_eq!(loaded.state.focus_order.len(), 2);
    check_invariants(&loaded.state);
}

#[test]
fn a_saved_profile_order_with_repeats_loads_each_profile_once_and_keeps_the_last_one() {
    let mut w = World::new();
    w.open();
    let home = w.default_profile();
    let mut w = hydrated_with_order(
        &w,
        serde_json::json!([home.as_str(), "gone", home.as_str(), home.as_str()]),
    );
    assert_eq!(
        w.state.profile_order.as_slice(),
        std::slice::from_ref(&home)
    );
    check_invariants(&w.state);
    let refused = w.try_act(Action::DeleteProfile {
        profile: home.clone(),
    });
    assert!(refused.is_err(), "the only profile can't be deleted");
    assert!(w.state.profiles.contains_key(&home));
}

#[test]
fn repeats_in_a_saved_profile_order_keep_the_first_position() {
    let mut w = World::new();
    w.open();
    let home = w.default_profile();
    let work = w.create_profile("Work");
    let mut w = hydrated_with_order(
        &w,
        serde_json::json!([work.as_str(), home.as_str(), work.as_str()]),
    );
    assert_eq!(
        w.state.profile_order.as_slice(),
        &[work.clone(), home.clone()]
    );
    check_invariants(&w.state);
    w.act(Action::DeleteProfile { profile: work });
    assert_eq!(
        w.state.profile_order.as_slice(),
        std::slice::from_ref(&home)
    );
    let refused = w.try_act(Action::DeleteProfile { profile: home });
    assert!(refused.is_err());
    check_invariants(&w.state);
}

#[test]
fn deleting_the_only_profile_is_refused_even_when_the_order_repeats_it() {
    let mut w = World::new();
    w.open();
    let home = w.default_profile();
    w.state.profile_order = std::sync::Arc::new(vec![home.clone(), home.clone()]);
    let refused = w.try_act(Action::DeleteProfile {
        profile: home.clone(),
    });
    assert!(refused.is_err(), "the only profile can't be deleted");
    assert!(w.state.profiles.contains_key(&home));
}

const PAGE: &str = "https://a.test/";
const NEWS: &str = "https://news.test/";

fn urls_in(w: &World, win: &WindowId, profile: &ProfileId) -> Vec<String> {
    let tabs = w.order(win).into_iter().map(|t| &w.state.tabs[&t]);
    tabs.filter(|t| &t.profile_id == profile && !t.url.is_empty())
        .map(|t| t.url.clone())
        .collect()
}

fn window_on_page(w: &mut World) -> (WindowId, TabId) {
    let win = w.open();
    let page = w.order(&win)[0].clone();
    navigate(w, &page, PAGE);
    (win, page)
}

fn navigate(w: &mut World, tab: &TabId, url: &str) {
    w.act(Action::Navigate {
        tab: tab.clone(),
        input: url.into(),
    });
}

struct TwoPins {
    w: World,
    home: ProfileId,
    work: ProfileId,
    moved: WindowId,
    kept: WindowId,
    in_work: TabId,
    in_home: TabId,
}

fn one_pin_in_two_profiles() -> TwoPins {
    let mut w = World::new();
    let home = w.default_profile();
    let work = work_profile(&mut w);
    let (kept, in_home) = window_on_page(&mut w);
    w.set_pin(&in_home, Some(TabPin::Row));
    let moved = w.open();
    let in_work = w.order(&moved)[0].clone();
    let tabs = w.order(&moved);
    to_profile(&mut w, tabs, &work, false);
    assert_eq!(w.state.tabs[&in_home].pin, None, "the page on screen stays");
    w.set_pin(&in_home, Some(TabPin::Row));
    let [a, b] = [&in_work, &in_home].map(|t| &w.state.tabs[t]);
    assert_eq!((a.pin_key(), &a.profile_id), (b.pin_key(), &work));
    TwoPins {
        w,
        home,
        work,
        moved,
        kept,
        in_work,
        in_home,
    }
}

fn to_profile(w: &mut World, tabs: Vec<TabId>, profile: &ProfileId, background: bool) {
    w.act(Action::MoveTabsToProfile {
        tabs,
        profile: profile.clone(),
        before: None,
        background,
    });
    check_invariants(&w.state);
}

fn folder_to_profile(w: &mut World, group: GroupId, to: &ProfileId, background: bool) -> GroupId {
    let out = w.act(Action::MoveGroupToProfile {
        group,
        profile: to.clone(),
        background,
        place: None,
    });
    check_invariants(&w.state);
    out.group.expect("the moved folder")
}

fn grouped(w: &mut World, tabs: &[&TabId], name: &str, pinned: bool) -> GroupId {
    w.act(Action::GroupTabs {
        tabs: tabs.iter().map(|t| (*t).clone()).collect(),
        name: name.into(),
        pinned,
    })
    .group
    .expect("a group")
}

fn assert_folder(w: &World, id: &GroupId, name: &str, urls: &[&str], why: &str) {
    let g = &w.state.groups[id];
    let held = g.tab_ids.iter().map(|t| w.state.tabs[t].url.as_str());
    assert_eq!(held.collect::<Vec<_>>(), urls, "{why}");
    assert!(g.pinned && g.name == name, "{why}");
}

#[test]
fn a_folder_moved_to_a_profile_that_already_has_its_pin_stays_a_folder() {
    for n in 0..16u8 {
        let [live, split, background, back] = [0, 1, 2, 3].map(|bit| n & (1 << bit) != 0);
        let why = format!("live {live} split {split} background {background} back {back}");
        let mut p = one_pin_in_two_profiles();
        let news = p.w.open_tab(&p.moved, NEWS);
        let outer = grouped(&mut p.w, &[&p.in_work, &news], "Outer", true);
        if split {
            p.w.act(Action::SplitTabs {
                tabs: vec![p.in_work.clone(), news.clone()],
                orientation: Orientation::Horizontal,
            });
        } else {
            grouped(&mut p.w, &[&news], "Inner", true);
        }
        let mail = p.w.open_tab(&p.kept, "https://mail.test/");
        p.w.set_pin(&mail, Some(TabPin::Row));
        if live {
            p.w.act(Action::ActivateTab {
                tab: p.in_home.clone(),
            });
        }
        assert_folder(&p.w, &outer, "Outer", &[PAGE, NEWS], &why);
        let mut folder = outer;
        let route = [&p.home, &p.work, &p.home];
        for to in &route[..if back { 3 } else { 1 }] {
            folder = folder_to_profile(&mut p.w, folder, to, background);
            assert_folder(&p.w, &folder, "Outer", &[PAGE, NEWS], &why);
            let nested = groups::descendants(&p.w.state.groups, folder.as_str());
            assert_eq!(nested.len(), usize::from(!split), "{why}");
            let pair = p.w.state.split_of(news.as_str());
            assert_eq!(pair.is_some(), split, "{why}");
            for pin in [&p.in_home, &mail] {
                assert_eq!(p.w.state.tabs[pin].pin, Some(TabPin::Row), "{why}");
            }
        }
    }
}

#[test]
fn a_folder_moved_to_a_profile_whose_pins_are_parked_stays_a_folder() {
    let mut p = one_pin_in_two_profiles();
    let folder = grouped(&mut p.w, &[&p.in_work], "Folder", true);
    p.w.act(Action::CloseWindow { window: p.kept });
    assert!(p.w.state.persisted.parked_pins.contains_key(&p.home));
    let folder = folder_to_profile(&mut p.w, folder, &p.home, false);
    assert_folder(&p.w, &folder, "Folder", &[PAGE], "parked");
    assert_eq!(urls_in(&p.w, &p.moved, &p.home), [PAGE, PAGE]);
}

#[test]
fn a_pin_moved_to_a_profile_that_keeps_it_in_a_folder_leaves_the_folder_whole() {
    let mut p = one_pin_in_two_profiles();
    let folder = grouped(&mut p.w, &[&p.in_home], "Folder", true);
    p.w.act(Action::ActivateTab { tab: p.in_home });
    to_profile(&mut p.w, vec![p.in_work], &p.home, false);
    assert_folder(&p.w, &folder, "Folder", &[PAGE], "kept");
}

#[test]
fn moving_a_windows_last_tab_to_another_profile_takes_it_out_of_every_window() {
    for (pinned, foldered) in [(true, false), (true, true), (false, false), (false, true)] {
        let why = format!("pinned {pinned} foldered {foldered}");
        let mut w = World::new();
        let home = w.default_profile();
        let work = work_profile(&mut w);
        w.set_setting("shareTabsAcrossWindows", !pinned);
        let (moved, page) = window_on_page(&mut w);
        if foldered {
            grouped(&mut w, &[&page], "Folder", pinned);
        } else if pinned {
            w.set_pin(&page, Some(TabPin::Row));
        }
        let kept = w.open();
        assert_eq!(urls_in(&w, &kept, &home), [PAGE], "{why}");
        for (to, left) in [(&work, 0), (&home, 1)] {
            let folder = w.state.groups.values().find(|g| g.window_id == moved);
            if let Some(folder) = folder.map(|g| g.id.clone()) {
                folder_to_profile(&mut w, folder, to, false);
            } else {
                to_profile(&mut w, vec![page.clone()], to, false);
            }
            assert_eq!(urls_in(&w, &kept, &home).len(), left, "{why}");
            let folders = w.state.groups.values().filter(|g| g.window_id == kept);
            assert_eq!(folders.count(), left * usize::from(foldered), "{why}");
        }
    }
}

#[test]
fn a_window_whose_last_tab_moved_to_another_profile_gets_none_back() {
    for both_windows in [false, true] {
        let mut w = World::new();
        let home = w.default_profile();
        let work = work_profile(&mut w);
        w.set_setting("shareTabsAcrossWindows", !both_windows);
        let (moved, page) = window_on_page(&mut w);
        w.set_pin(&page, Some(TabPin::Row));
        let kept = w.open();
        let [copy, other] = [0, 1].map(|i| w.order(&kept)[i].clone());
        let tabs = if both_windows {
            navigate(&mut w, &other, NEWS);
            grouped(&mut w, &[&copy, &other], "Folder", true);
            vec![copy, page, other]
        } else {
            w.act(Action::ActivateTab { tab: copy });
            w.order(&moved)
        };
        to_profile(&mut w, tabs, &work, false);
        let emptied = if both_windows { &kept } else { &moved };
        assert_eq!(urls_in(&w, emptied, &home).len(), 0, "{both_windows}");
    }
}

#[test]
fn copies_removed_with_their_own_pages_can_be_reopened() {
    let own_page = |i: usize| format!("https://own{i}.test/");
    let show_at = |w: &mut World, win: &WindowId, i: usize, url: String| {
        let tab = w.order(win)[i].clone();
        w.act(Action::ActivateTab { tab });
        let tab = w.order(win)[i].clone();
        w.act(Action::UpdatePage {
            tab,
            update: PageUpdate {
                url: Some(url),
                ..Default::default()
            },
        });
    };
    for (own, pins) in [(true, 1), (false, 1), (true, MAX_CLOSED_TABS + 1)] {
        let mut w = World::new();
        let home = w.default_profile();
        let work = work_profile(&mut w);
        let other = w.create_profile("Other");
        w.set_setting("pinnedTabsReopenAtPinnedUrl", false);
        let (moved, _) = window_on_page(&mut w);
        for i in 1..pins {
            w.open_tab(&moved, &format!("https://a{i}.test/"));
        }
        for tab in w.order(&moved) {
            w.set_pin(&tab, Some(TabPin::Row));
        }
        let kept = w.open();
        if own {
            for i in 0..pins {
                show_at(&mut w, &kept, i, own_page(i));
            }
            let mut tabs = w.order(&kept);
            let blank = tabs.pop().expect("the window's own tab");
            w.act(Action::ActivateTab { tab: blank });
            w.act(Action::SleepTabs { tabs });
        }
        for (kind, profile) in [
            (WindowKind::Incognito, None),
            (WindowKind::LittleArdia, Some(home.clone())),
            (WindowKind::Main, Some(other)),
        ] {
            let opened = w.act(Action::OpenWindow {
                kind,
                profile,
                url: Some(own_page(0)),
                frame: None,
            });
            assert!(opened.window.is_some());
        }
        let once = w.open_tab(&kept, &own_page(0));
        w.act(Action::CloseTabs {
            tabs: vec![once],
            last_closes_window: false,
        });
        assert_eq!(w.state.closed.tabs.len(), 1);
        for i in 0..pins {
            show_at(&mut w, &moved, i, format!("https://news{i}.test/"));
        }
        let before = urls_in(&w, &kept, &home);
        assert_eq!(before.contains(&own_page(0)), own, "{before:?}");
        let tabs = w.order(&moved);
        to_profile(&mut w, tabs, &work, false);
        assert_eq!(urls_in(&w, &moved, &work).len(), pins);
        assert!(urls_in(&w, &kept, &home).is_empty());
        if !own {
            assert_eq!(w.state.closed.tabs.len(), 1);
            continue;
        }
        assert_eq!(w.state.closed.tabs.len(), pins.max(2));
        let closed = w.state.closed.tabs.iter().rev().take(pins);
        let closed: HashSet<_> = closed.map(|c| c.tab.url.clone()).collect();
        assert_eq!(closed, (0..pins).map(own_page).collect());
        w.act(Action::ReopenClosed { window: None });
        let regular =
            |t: &TabId| w.state.windows[&w.state.tabs[t].window_id].kind == WindowKind::Main;
        let mut open = w.state.tabs.values().filter(|t| t.profile_id == home);
        assert!(open.any(|t| regular(&t.id) && closed.contains(&t.url)));
        check_invariants(&w.state);
    }
}

fn shared_layout(slots: usize) -> (World, [WindowId; 2], [ProfileId; 3]) {
    let mut w = World::new();
    w.set_setting("shareTabsAcrossWindows", true);
    let work = work_profile(&mut w);
    let profiles = [w.default_profile(), work, w.create_profile("Other")];
    let windows = [w.open(), w.open()];
    for slot in (0..6).filter(|slot| slots & (1 << slot) != 0) {
        let url = format!("https://page{}.test/", slot % 4);
        w.tab_in(&windows[slot % 2], &profiles[slot / 2], &url);
        for (kind, profile) in [
            (WindowKind::LittleArdia, Some(&profiles[slot / 2])),
            (WindowKind::Incognito, None),
        ] {
            w.act(Action::OpenWindow {
                kind,
                profile: profile.cloned(),
                url: Some(url.clone()),
                frame: None,
            });
        }
    }
    (w, windows, profiles)
}

fn pages_of(w: &World, windows: &[WindowId], profile: &ProfileId) -> HashSet<String> {
    let lists = windows.iter().flat_map(|win| urls_in(w, win, profile));
    lists.collect()
}

#[test]
fn every_move_that_empties_a_profile_in_a_window_keeps_its_pages() {
    let mut listed = 0;
    for slots in 1..64 {
        let (start, windows, profiles) = shared_layout(slots);
        let tabs: Vec<TabId> = windows.iter().flat_map(|win| start.order(win)).collect();
        for (first, second) in tabs.iter().flat_map(|a| tabs.iter().map(move |b| (a, b))) {
            for target in &profiles {
                let mut w = World::from_state(start.state.clone());
                w.ids = IdGen::with_launch("move");
                let mut moving = vec![first.clone(), second.clone()];
                moving.dedup();
                w.act(Action::MoveTabsToProfile {
                    tabs: moving.clone(),
                    profile: target.clone(),
                    before: None,
                    background: true,
                });
                let why = format!("slots {slots:06b} moving {moving:?} to {target}");
                let old: HashSet<_> = start.state.closed.tabs.iter().map(|c| &c.id).collect();
                let new = w.state.closed.tabs.iter().filter(|c| !old.contains(&c.id));
                let new: Vec<_> = new.collect();
                let batch = new.first().and_then(|c| c.close_batch.clone());
                assert!(new.len() < 2 || batch.is_some(), "{why}");
                assert!(new.iter().all(|c| c.close_batch == batch), "{why}");
                for from in profiles.iter().filter(|p| *p != target) {
                    let emptied = |win: &WindowId| {
                        let shows = |w: &World| {
                            let mut tabs = w.order(win).into_iter();
                            tabs.any(|t| w.state.tabs[&t].profile_id == *from)
                        };
                        shows(&start) && !shows(&w)
                    };
                    if !windows.iter().any(emptied) {
                        continue;
                    }
                    let mut kept = pages_of(&w, &windows, from);
                    let moved = moving.iter();
                    let moved = moved.filter(|t| start.state.tabs[*t].profile_id == *from);
                    let moved = moved.filter_map(|t| w.state.tabs.get(t));
                    kept.extend(moved.map(|t| t.url.clone()));
                    for page in pages_of(&start, &windows, from) {
                        let entries = new.iter().filter(|c| c.tab.url == page);
                        let entries = entries.filter(|c| c.tab.profile_id == *from).count();
                        assert_eq!(entries, usize::from(!kept.contains(&page)), "{why}: {page}");
                        listed += entries;
                    }
                }
            }
        }
    }
    assert!(listed > 0);
}

#[test]
fn one_move_that_removes_more_pages_than_recently_closed_holds_keeps_them_all() {
    for pins in 0..3 {
        let (mut w, [one, two], [home, work, other]) = shared_layout(0);
        w.set_setting("pinnedTabsReopenAtPinnedUrl", false);
        let mut moving = vec![w.tab_in(&one, &home, PAGE)];
        w.tab_in(&one, &other, NEWS);
        let mut urls: HashSet<String> = (0..=MAX_CLOSED_TABS)
            .map(|i| format!("https://work{i}.test/"))
            .collect();
        for i in 0..pins {
            let own = format!("https://own{i}.test/");
            let pinned = format!("https://pinned{i}.test/");
            let pin = w.tab_in(&one, &home, &pinned);
            w.set_pin(&pin, Some(TabPin::Row));
            let blank = w.order(&two).into_iter();
            let mut blank = blank.filter(|t| w.state.tabs[t].url.is_empty());
            let blank = blank.next().expect("the window's own tab");
            let copy_in = |w: &World, win: &WindowId| {
                let mut tabs = w.order(win).into_iter();
                let copy = tabs.find(|t| w.state.tabs[t].pin_key() == pin.as_str());
                copy.expect("a copy of the pin")
            };
            for (win, url) in [(&two, &own), (&one, &pinned)] {
                let tab = copy_in(&w, win);
                w.act(Action::ActivateTab { tab });
                let tab = copy_in(&w, win);
                w.act(Action::UpdatePage {
                    tab: tab.clone(),
                    update: PageUpdate {
                        url: Some(url.clone()),
                        ..Default::default()
                    },
                });
                if win == &two {
                    w.act(Action::ActivateTab { tab: blank.clone() });
                    w.act(Action::SleepTabs { tabs: vec![tab] });
                }
            }
            assert!(urls_in(&w, &two, &home).contains(&own));
            moving.push(copy_in(&w, &one));
        }
        moving.extend(urls.iter().map(|url| w.tab_in(&two, &work, url)));
        for id in &moving {
            let tab = Arc::make_mut(&mut w.state.tabs).get_mut(id);
            Arc::make_mut(tab.expect("a tab")).pinned_favicon = Some(Arc::new(PinnedFavicon {
                host: "old.test".into(),
                icon: None,
            }));
        }
        to_profile(&mut w, moving, &other, true);
        urls.extend((0..pins).map(|i| format!("https://own{i}.test/")));
        let closed = w.state.closed.tabs.iter();
        let listed: HashSet<String> = closed.map(|c| c.tab.url.clone()).collect();
        assert_eq!(listed, urls, "{pins}");
        let mut closed = w.state.closed.tabs.iter();
        assert!(closed.all(|c| c.tab.pinned_favicon.is_none()), "{pins}");
    }
}

#[test]
fn a_window_without_the_profiles_pins_gets_none_when_its_last_tab_moves_out() {
    let mut w = World::new();
    let home = w.default_profile();
    let work = work_profile(&mut w);
    let (kept, page) = window_on_page(&mut w);
    w.set_pin(&page, Some(TabPin::Row));
    let moved = w.open();
    let copy = w.order(&moved)[0].clone();
    assert!(w.state.tabs[&copy].is_pinned());
    let state = &mut w.state;
    Arc::make_mut(&mut state.tabs).shift_remove(&copy);
    let window = Arc::make_mut(&mut state.windows).get_mut(&moved);
    Arc::make_mut(window.expect("the window"))
        .tab_ids
        .retain(|t| *t != copy);
    let tabs = w.order(&moved);
    to_profile(&mut w, tabs, &work, false);
    let left = w.order(&moved).into_iter();
    let left = left.filter(|t| w.state.tabs[t].profile_id == home);
    assert_eq!(left.count(), 0);
    assert_eq!(urls_in(&w, &kept, &home), [PAGE]);
}
