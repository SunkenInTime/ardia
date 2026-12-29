use ardia_state::TabId;
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::model::{Orientation, TabPin};
use ardia_state::settings::SettingsPatch;
use serde_json::json;

use crate::common::Harness;

fn harness() -> Harness {
    let h = Harness::new("moves");
    h.settings(SettingsPatch::new().set("cliControl", true));
    h
}

fn move_top(h: &Harness, tab: &TabId, pin: Option<TabPin>) {
    let answer = h
        .app
        .answer_control(
            "apply",
            &json!({
                "ops": [{"op": "tab.move", "tabs": [tab.as_str()], "group": null}]
            }),
        )
        .expect("apply answers");
    h.pump();
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["applied"], 1, "{answer}");
    assert_eq!(answer["results"][0]["tabs"], json!([tab.as_str()]));
    let state = h.state();
    assert!(state.group_of(tab.as_str()).is_none());
    assert_eq!(state.tabs[tab].pin, pin);
}

fn out_of_group(pinned: bool, nested: bool) {
    let h = harness();
    let window = h.window();
    let moving = h.open(&window, "https://moving.example/");
    let kept = h.open(&window, "https://kept.example/");
    let next = h.open(&window, "https://next.example/");
    let group = |tabs| {
        h.act(Action::GroupTabs {
            tabs,
            name: String::new(),
            pinned,
        })
        .group
        .expect("group")
    };
    group(vec![moving.clone(), kept.clone()]);
    if nested {
        group(vec![moving.clone()]);
    }
    group(vec![next.clone()]);
    let order = || {
        let state = h.state();
        state.windows[&window]
            .tab_ids
            .iter()
            .filter(|id| [&moving, &kept, &next].contains(id))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(order(), [moving.clone(), kept.clone(), next.clone()]);
    move_top(&h, &moving, pinned.then_some(TabPin::Row));
    assert_eq!(order(), [kept, moving, next]);
}

fn nested(h: &Harness, tabs: &[TabId], pinned: bool, depth: usize) -> ardia_state::GroupId {
    let kept = h.open(&h.window(), "https://kept.example/");
    let group = |tabs| {
        h.act(Action::GroupTabs {
            tabs,
            name: String::new(),
            pinned,
        })
        .group
        .expect("group")
    };
    let root = group([tabs, &[kept]].concat());
    for _ in 0..depth {
        group(tabs.to_vec());
    }
    let state = h.state();
    let inner = state.group_of(tabs[0].as_str()).expect("nested member");
    assert_eq!(
        ardia_state::groups::depth(&state.groups, inner.id.as_str()),
        depth
    );
    root
}

fn regroup(source: bool, pinned: bool, count: usize, depth: usize) {
    let h = harness();
    let tabs: Vec<_> = (0..count)
        .map(|i| h.open(&h.window(), &format!("https://page.example/{i}")))
        .collect();
    let root = nested(&h, &tabs, source, depth);
    let ids: Vec<_> = tabs.iter().map(TabId::as_str).collect();
    let answer = h
        .app
        .answer_control(
            "apply",
            &json!({"ops": [{"op": "group.create", "tabs": ids, "pinned": pinned}]}),
        )
        .expect("apply answers");
    h.pump();
    assert_eq!(
        answer["ok"], true,
        "{source} -> {pinned}, depth {depth}: {answer}"
    );
    assert_eq!(answer["applied"], 1);
    let state = h.state();
    let group = state.group_of(tabs[0].as_str()).expect("new group");
    assert_eq!(answer["results"][0]["group"], group.id.as_str());
    assert_eq!(answer["results"][0]["tabs"], json!(ids));
    assert_eq!(group.parent_id, None);
    assert_eq!(group.pinned, pinned);
    assert_eq!(group.tab_ids, tabs, "{source} -> {pinned}, depth {depth}");
    assert_eq!(state.groups[&root].tab_ids.len(), 1);
    if source == pinned {
        let mut block = tabs;
        block.extend_from_slice(&state.groups[&root].tab_ids);
        let order = &state.windows[&group.window_id].tab_ids;
        assert!(order.windows(block.len()).any(|ids| ids == block));
    }
    assert_eq!(state.groups.len(), 2);
}

#[test]
fn group_create_takes_a_nested_pin_to_the_top_level() {
    regroup(true, true, 1, 1);
}

#[test]
fn group_create_leaves_every_ancestor_in_either_section() {
    for source in [false, true] {
        for pinned in [false, true] {
            regroup(source, pinned, 2, 3);
        }
    }
    regroup(true, false, 2, ardia_state::groups::MAX_GROUP_DEPTH);
}

#[test]
fn unpin_leaves_every_pinned_ancestor() {
    let h = harness();
    let tab = h.open(&h.window(), "https://page.example/");
    let root = nested(&h, std::slice::from_ref(&tab), true, 2);
    let sibling = h.open(&h.window(), "https://sibling.example/");
    h.act(Action::AddToGroup {
        group: root.clone(),
        tabs: vec![sibling.clone()],
    });
    let answer = h
        .app
        .answer_control(
            "apply",
            &json!({"ops": [{"op": "tab.unpin", "tabs": [tab.as_str(), sibling.as_str()]}]}),
        )
        .expect("apply answers");
    h.pump();
    assert_eq!(answer["ok"], true, "{answer}");
    let state = h.state();
    for id in [tab, sibling] {
        assert!(state.group_of(id.as_str()).is_none());
        assert!(!state.in_pinned_container(id.as_str()));
    }
    assert_eq!(state.groups[&root].tab_ids.len(), 1);
}

#[test]
fn move_into_an_ancestor_stops_at_that_folder() {
    let h = harness();
    let a = h.open(&h.window(), "https://a.example/");
    let b = h.open(&h.window(), "https://b.example/");
    let keep = h.open(&h.window(), "https://child.example/");
    let root = nested(&h, &[a.clone(), b.clone(), keep.clone()], true, 3);
    let tabs = [a.as_str(), b.as_str()];
    let answer = h
        .app
        .answer_control(
            "apply",
            &json!({"ops": [{"op": "tab.move", "tabs": tabs, "group": root.as_str()}]}),
        )
        .expect("apply answers");
    h.pump();
    assert_eq!(answer["ok"], true, "{answer}");
    let state = h.state();
    for tab in tabs {
        assert_eq!(state.group_of(tab).expect("member").id, root);
    }
    assert_ne!(state.group_of(keep.as_str()).expect("child").id, root);
    assert!(state.groups[&root].tab_ids.starts_with(&[keep, a, b]));
}

#[test]
fn grouping_loose_tabs_skips_selected_anchors() {
    let h = harness();
    let window = h.window();
    let a = h.open(&window, "https://a.example/");
    let b = h.open(&window, "https://b.example/");
    let c = h.open(&window, "https://c.example/");
    let tabs = [a.as_str(), b.as_str()];
    let answer = h
        .app
        .answer_control(
            "apply",
            &json!({"ops": [{"op": "group.create", "tabs": tabs, "pinned": false}]}),
        )
        .expect("apply answers");
    h.pump();
    assert_eq!(answer["ok"], true, "{answer}");
    assert!(h.state().windows[&window].tab_ids.ends_with(&[a, b, c]));
}

#[test]
fn top_between_pinned_groups_becomes_a_row() {
    out_of_group(true, false);
}

#[test]
fn top_leaves_every_pinned_group() {
    out_of_group(true, true);
}

#[test]
fn top_leaves_every_unpinned_group() {
    out_of_group(false, false);
    out_of_group(false, true);
}

#[test]
fn top_preserves_top_level_sections() {
    let h = harness();
    for pin in [None, Some(TabPin::Row), Some(TabPin::TILE)] {
        let tab = h.open(&h.window(), "https://top.example/");
        h.act(Action::SetPin {
            tab: tab.clone(),
            pin: pin.clone(),
        });
        move_top(&h, &tab, pin);
    }
}

#[test]
fn after_the_last_tab_moves_the_whole_selection_to_the_end_in_order() {
    let h = harness();
    let window = h.window();
    let a = h.open(&window, "https://a.example/");
    let b = h.open(&window, "https://b.example/");
    let last = h.open(&window, "https://last.example/");
    let answer = h.app.answer_control("apply", &json!({
        "ops": [{"op": "tab.move", "tabs": [b.as_str(), a.as_str()], "after": last.as_str()}]
    })).expect("apply answers");
    h.pump();
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["applied"], 1, "{answer}");
    assert!(h.state().windows[&window].tab_ids.ends_with(&[last, b, a]));
}

#[test]
fn a_pin_the_command_moves_into_a_folder_keeps_its_own_address() {
    const HOME: &str = "https://docs.example/";
    const AWAY: &str = "https://docs.example/chapter-2";
    let mut lost = Vec::new();
    let cases = ["row", "tile", "folder", "nested", "split"]
        .into_iter()
        .flat_map(|from| {
            ["tab.move", "group.create", "group.create inside"]
                .into_iter()
                .flat_map(move |op| [false, true].map(|elsewhere| (from, op, elsewhere)))
        });
    for (from, op, elsewhere) in cases {
        let refused = match from {
            "tile" => op != "tab.move" || elsewhere,
            "split" => elsewhere,
            _ => false,
        };
        if refused {
            continue;
        }
        let h = harness();
        let window = h.window();
        let page = h.open(&window, HOME);
        let partner = h.open(&window, "https://partner.example/");
        let mate = h.open(&window, "https://mate.example/");
        let profile = if elsewhere {
            h.act(Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            })
            .profile
            .expect("a profile")
        } else {
            h.profile()
        };
        let opened = h
            .app
            .answer_control(
                "apply",
                &json!({ "ops": [{
                    "op": "open",
                    "urls": ["https://other.example/"],
                    "window": window.as_str(),
                    "profile": profile.as_str(),
                }] }),
            )
            .expect("apply answers");
        h.pump();
        assert_eq!(opened["ok"], true, "{opened}");
        let other = TabId::new(opened["results"][0]["tabs"][0].as_str().expect("a tab"));
        let folder = |tabs| {
            h.act(Action::GroupTabs {
                tabs,
                name: String::new(),
                pinned: true,
            })
            .group
            .expect("a folder")
        };
        let group = folder(vec![other.clone()]);
        match from {
            "row" | "tile" => {
                h.act(Action::SetPin {
                    tab: page.clone(),
                    pin: Some(if from == "row" {
                        TabPin::Row
                    } else {
                        TabPin::TILE
                    }),
                });
            }
            "split" => {
                folder(vec![page.clone(), partner.clone(), mate.clone()]);
                h.act(Action::SplitTabs {
                    tabs: vec![page.clone(), partner.clone()],
                    orientation: Orientation::Horizontal,
                });
            }
            _ => {
                folder(vec![page.clone(), mate.clone()]);
                if from == "nested" {
                    folder(vec![page.clone()]);
                }
            }
        }
        h.act(Action::UpdatePage {
            tab: page.clone(),
            update: PageUpdate {
                url: Some(AWAY.into()),
                ..PageUpdate::default()
            },
        });
        assert_eq!(h.state().tabs[&page].pinned_url.as_deref(), Some(HOME));
        let tabs = json!([page.as_str()]);
        let step = match op {
            "tab.move" => json!({"op": "tab.move", "tabs": tabs, "group": group.as_str()}),
            "group.create" => json!({
                "op": "group.create",
                "tabs": tabs,
                "pinned": true,
                "profile": profile.as_str(),
            }),
            _ => json!({"op": "group.create", "tabs": tabs, "parent": group.as_str()}),
        };
        let answer = h
            .app
            .answer_control("apply", &json!({ "ops": [step] }))
            .expect("apply answers");
        h.pump();
        assert_eq!(answer["ok"], true, "{from} {op}: {answer}");
        let state = h.state();
        let page = TabId::new(answer["results"][0]["tabs"][0].as_str().expect("a tab"));
        assert_eq!(state.tabs[&page].profile_id, profile, "{from} {op}");
        let home = state.group_of(page.as_str()).expect("in a folder");
        assert!(home.pinned, "{from} {op}");
        if op == "group.create" {
            assert!(home.parent_id.is_none(), "{from} {op}");
            let mut moved = vec![page.clone()];
            if from == "split" {
                moved.push(partner);
            }
            let mut expected = moved.clone();
            if from == "row" {
                expected.push(other);
            } else {
                expected.insert(0, other);
                if !elsewhere {
                    expected.push(mate);
                }
            }
            let order: Vec<TabId> = state.windows[&window]
                .tab_ids
                .iter()
                .filter(|t| state.tabs[*t].profile_id == profile)
                .filter(|t| state.in_pinned_container(t.as_str()))
                .cloned()
                .collect();
            if home.tab_ids != moved || order != expected {
                lost.push(format!(
                    "{from} {op} {elsewhere}: {:?} in {order:?} instead of {moved:?} in {expected:?}",
                    home.tab_ids
                ));
            }
        }
        if state.tabs[&page].pinned_url.as_deref() != Some(HOME) {
            lost.push(format!(
                "{from} {op} {elsewhere}: {:?}",
                state.tabs[&page].pinned_url
            ));
        }
    }
    assert!(lost.is_empty(), "{lost:#?}");
}

#[test]
fn a_pane_moved_to_another_profiles_folder_leaves_its_partner_in_place() {
    const HOME: &str = "https://docs.example/";
    const AWAY: &str = "https://docs.example/chapter-2";
    let h = harness();
    let window = h.window();
    let [page, partner, mate] =
        [HOME, "https://partner.example/", "https://mate.example/"].map(|url| h.open(&window, url));
    let work = h
        .act(Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        })
        .profile
        .expect("a profile");
    let apply = |op: serde_json::Value| {
        let answer = h
            .app
            .answer_control("apply", &json!({ "ops": [op] }))
            .expect("apply answers");
        h.pump();
        assert_eq!(answer["ok"], true, "{answer}");
        answer
    };
    let opened = apply(json!({
        "op": "open",
        "urls": ["https://other.example/"],
        "window": window.as_str(),
        "profile": work.as_str(),
    }));
    let other = TabId::new(opened["results"][0]["tabs"][0].as_str().expect("a tab"));
    let folder = |tabs| {
        h.act(Action::GroupTabs {
            tabs,
            name: String::new(),
            pinned: true,
        })
        .group
        .expect("a folder")
    };
    let to = folder(vec![other]);
    let from = folder(vec![page.clone(), partner.clone(), mate.clone()]);
    h.act(Action::SplitTabs {
        tabs: vec![page.clone(), partner.clone()],
        orientation: Orientation::Horizontal,
    });
    h.act(Action::UpdatePage {
        tab: page.clone(),
        update: PageUpdate {
            url: Some(AWAY.into()),
            ..PageUpdate::default()
        },
    });
    apply(json!({"op": "tab.move", "tabs": [page.as_str()], "group": to.as_str()}));
    let state = h.state();
    assert_eq!(state.tabs[&page].profile_id, work);
    assert_eq!(state.tabs[&page].pinned_url.as_deref(), Some(HOME));
    assert!(state.groups[&to].tab_ids.contains(&page));
    assert_eq!(state.groups[&from].tab_ids, [partner.clone(), mate]);
    assert_eq!(state.tabs[&partner].pin, None);
}

#[test]
fn a_script_that_repeats_the_icon_a_tile_has_keeps_its_letters() {
    let h = harness();
    h.settings(
        SettingsPatch::new()
            .set("minimalismMode", true)
            .set("minimalismPinnedIcons", "letters"),
    );
    let tile = h.open(&h.window(), "https://mail.example/");
    h.act(Action::SetPin {
        tab: tile.clone(),
        pin: Some(TabPin::TILE),
    });
    let set_icon = |icon: &str| {
        let ops = json!({"ops": [{"op": "tab.icon", "tab": tile.as_str(), "icon": icon}]});
        let answer = h.app.answer_control("apply", &ops).expect("apply answers");
        h.pump();
        assert_eq!(answer["ok"], true, "{answer}");
        assert_eq!(answer["applied"], 1, "{answer}");
        let tab = h.state().tabs[&tile].clone();
        assert_eq!(tab.custom_icon.as_deref(), Some(icon));
        tab.tile_letters.clone()
    };
    set_icon("symbol:star");
    h.act(Action::SetTileLetters {
        tab: tile.clone(),
        letters: Some("GM".into()),
    });
    assert_eq!(set_icon("symbol:star").as_deref(), Some("GM"));
    assert_eq!(set_icon("symbol:heart"), None);
}
