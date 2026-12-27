use std::sync::Arc;

use crate::common::{World, check_invariants, lost_for_good};
use ardia_state::actions::{Action, NewTab, PageUpdate, ProfileLane, ProfilePatch};
use ardia_state::model::{PageKind, TabPin};
use ardia_state::persistence::session::{LoadOptions, session_from_doc};
use ardia_state::profiles::Profile;
use ardia_state::saved_layout::{LayoutPin, LayoutTab, SavedLayout};
use ardia_state::tabs::Tab;
use ardia_state::windows::WindowKind;
use ardia_state::{BrowserState, ProfileId, TabId, WindowId};
use serde_json::Value;

const T1: i64 = 1_800_000_000_000;

fn tiles(state: &BrowserState, window: &WindowId) -> Vec<String> {
    state.windows[window]
        .tab_ids
        .iter()
        .map(|id| &state.tabs[id])
        .filter(|t| t.pin.as_ref().is_some_and(TabPin::is_tile))
        .map(|t| t.pinned_url.clone().unwrap_or_else(|| t.url.clone()))
        .collect()
}

fn profile_tiles(state: &BrowserState, window: &WindowId, profile: &ProfileId) -> Vec<String> {
    state.windows[window]
        .tab_ids
        .iter()
        .map(|id| &state.tabs[id])
        .filter(|t| &t.profile_id == profile && t.pin.as_ref().is_some_and(TabPin::is_tile))
        .map(|t| t.pinned_url.clone().unwrap_or_else(|| t.url.clone()))
        .collect()
}

fn pin_tile(w: &mut World, window: &WindowId, url: &str) {
    let tab = w.open_tab(window, url);
    w.act(Action::SetPin {
        tab,
        pin: Some(TabPin::TILE),
    });
}

fn without_tiles_in(state: &BrowserState, window: &WindowId) -> BrowserState {
    let Value::Object(mut doc) = state.to_session_value() else {
        panic!("session is not an object");
    };
    let mut dropped: Vec<String> = Vec::new();
    if let Some(Value::Array(tabs)) = doc.get_mut("tabs") {
        tabs.retain(|t| {
            let here = t.get("windowId").and_then(Value::as_str) == Some(window.as_str());
            let tile = t
                .get("pin")
                .and_then(|p| p.get("as"))
                .and_then(Value::as_str)
                == Some("tile");
            if here && tile {
                dropped.extend(t.get("id").and_then(Value::as_str).map(str::to_owned));
            }
            !(here && tile)
        });
    }
    if let Some(Value::Array(windows)) = doc.get_mut("windows") {
        for w in windows.iter_mut() {
            if let Some(Value::Array(ids)) = w.get_mut("tabIds") {
                ids.retain(|id| {
                    !id.as_str()
                        .is_some_and(|id| dropped.iter().any(|d| d == id))
                });
            }
        }
    }
    assert!(!dropped.is_empty(), "the second window had tiles to drop");
    let (data, _) = session_from_doc(doc, LoadOptions::default());
    BrowserState::from_session(data, T1)
}

#[test]
fn a_window_saved_without_the_profiles_top_apps_gets_them_at_load() {
    let mut w = World::new();
    let a = w.open();
    let b = w.open();
    pin_tile(&mut w, &a, "https://mail.example/");
    assert_eq!(tiles(&w.state, &b), tiles(&w.state, &a));
    let source = w.state.windows[&a]
        .tab_ids
        .iter()
        .find(|id| w.state.tabs[*id].pin.is_some())
        .cloned()
        .expect("the tile");
    w.act(Action::UpdatePage {
        tab: source,
        update: ardia_state::actions::PageUpdate {
            favicon: Some(Some("https://mail.example/favicon.ico".into())),
            ..Default::default()
        },
    });
    let loaded = without_tiles_in(&w.state, &b);
    let copy = loaded.windows[&b]
        .tab_ids
        .iter()
        .map(|id| &loaded.tabs[id])
        .find(|t| t.pin.is_some())
        .expect("the copied tile");
    assert_eq!(
        copy.favicon.as_deref(),
        Some("https://mail.example/favicon.ico"),
        "the copy keeps the tile's icon"
    );
    assert_eq!(tiles(&loaded, &b), ["https://mail.example/"]);
    assert_eq!(tiles(&loaded, &a), ["https://mail.example/"]);
    check_invariants(&loaded);
}

fn with_work_profile() -> (World, ProfileId) {
    let w = World::new();
    let work = ProfileId::new("work");
    let mut s = w.state;
    let mut p = Profile::new(work.clone(), "Work", ardia_theme::ProfileColor::Plum, 0);
    p.share_top_apps = true;
    p.data_id = Some(ProfileId::default_profile().to_string());
    Arc::make_mut(&mut s.profiles).insert(work.clone(), Arc::new(p));
    Arc::make_mut(&mut s.profile_order).push(work.clone());
    (World::from_state(s), work)
}

fn share_top_apps(w: &mut World) {
    w.act(Action::UpdateProfile {
        profile: ProfileId::default_profile(),
        patch: ardia_state::actions::ProfilePatch {
            share_top_apps: Some(true),
            ..Default::default()
        },
    });
}

#[test]
fn reopening_the_last_window_keeps_shared_top_apps_before_switching_spaces() {
    let (mut w, work) = with_work_profile();
    let personal = w.default_profile();
    let window = w.open();
    w.open_tab(&window, "https://personal.example/");
    share_top_apps(&mut w);
    w.act(Action::SwitchProfile {
        window: window.clone(),
        profile: work.clone(),
    });
    pin_tile(&mut w, &window, "https://mail.example/");
    let tile = w.active(&window);
    assert_eq!(w.state.tabs[&tile].pin, Some(TabPin::TILE));
    let regular = w.open_tab(&window, "https://work.example/");
    for tab in [regular, tile] {
        let mut w = World::from_state(w.state.clone());
        w.act(Action::ActivateTab { tab });
        let active = w.active_url(&window);
        w.act(Action::CloseWindow {
            window: window.clone(),
        });
        let Value::Object(doc) = w.state.to_session_value() else {
            panic!()
        };
        let (data, dropped) = session_from_doc(doc, LoadOptions::default());
        assert_eq!(dropped, 0);
        let mut w = World::from_state(BrowserState::from_session(data, T1));
        let restored = w.act(Action::OpenLastWindowOrNew).window.unwrap();
        assert_eq!(w.state.windows[&restored].profile_id, work);
        assert_eq!(w.active_url(&restored), active);
        for profile in [&work, &personal] {
            assert_eq!(
                profile_tiles(&w.state, &restored, profile),
                ["https://mail.example/"]
            );
        }
        check_invariants(&w.state);
    }
}

#[test]
fn profiles_sharing_top_apps_copy_tiles_to_each_other() {
    let (mut w, work_profile) = with_work_profile();
    let home = w.open();
    let work = w.open();
    w.act(Action::SwitchProfile {
        window: work.clone(),
        profile: work_profile.clone(),
    });
    pin_tile(&mut w, &home, "https://mail.example/");
    assert!(profile_tiles(&w.state, &work, &work_profile).is_empty());
    share_top_apps(&mut w);
    assert_eq!(w.state.persisted.top_apps_merged, "default,work");
    assert_eq!(
        profile_tiles(&w.state, &work, &work_profile),
        ["https://mail.example/"],
        "turning sharing on copies the tiles"
    );
    w.act(Action::SwitchProfile {
        window: work.clone(),
        profile: work_profile,
    });
    let news = w.open_tab(&work, "https://news.example/");
    w.set_pin(&news, Some(TabPin::TILE));
    assert_eq!(
        profile_tiles(&w.state, &home, &ProfileId::default_profile()),
        ["https://mail.example/", "https://news.example/"],
        "a tile pinned in one profile reaches the other"
    );
    check_invariants(&w.state);
}

#[test]
fn sync_writes_leave_joined_circles_alone_and_mirrors_are_counted() {
    let (mut w, work_profile) = with_work_profile();
    let home = w.open();
    let work = w.open();
    w.act(Action::SwitchProfile {
        window: work.clone(),
        profile: work_profile.clone(),
    });
    share_top_apps(&mut w);
    let mirrored = ardia_state::telemetry_hooks::held_top_apps_sharing();
    let news = w.open_tab(&home, "https://news.example/");
    ardia_state::sync_writes::from_sync(|| {
        w.set_pin(&news, Some(TabPin::TILE));
    });
    assert!(
        profile_tiles(&w.state, &work, &work_profile).is_empty(),
        "a tile synced into one profile is not copied again"
    );
    let mail = w.open_tab(&home, "https://mail.example/");
    w.set_pin(&mail, Some(TabPin::TILE));
    assert!(
        profile_tiles(&w.state, &work, &work_profile).contains(&"https://mail.example/".to_owned()),
        "a tile pinned here still reaches the other profile"
    );
    let after = ardia_state::telemetry_hooks::held_top_apps_sharing();
    assert!(
        after.len() > mirrored.len() || after.len() == ardia_state::telemetry_hooks::MAX_HELD,
        "the copy is counted"
    );
    let last = after
        .iter()
        .rev()
        .find(|(event, _)| *event == "top_apps_mirrored")
        .expect("a mirror record");
    assert_eq!(last.1["from_sync"], Value::Bool(false));
    check_invariants(&w.state);
}

#[test]
fn a_synced_emptied_park_stays_as_an_empty_park() {
    let (mut w, work_profile) = with_work_profile();
    let home = w.open();
    share_top_apps(&mut w);
    pin_tile(&mut w, &home, "https://mail.example/");
    assert!(
        w.state.persisted.parked_pins.contains_key(&work_profile),
        "the unshown profile keeps its tiles parked"
    );
    let prev = w.state.clone();
    let mut next = prev.clone();
    Arc::make_mut(&mut next.persisted)
        .parked_pins
        .shift_remove(&work_profile);
    let ids = ardia_state::ids::IdGen::with_launch("park");
    let synced = ardia_state::sync_writes::from_sync(|| next.settled_after(&prev, T1, &ids));
    let park = synced
        .persisted
        .parked_pins
        .get(&work_profile)
        .expect("the emptied park is kept");
    assert!(park.tabs.is_empty() && park.groups.is_empty());
}

#[test]
fn pinned_group_edits_cannot_erase_shared_top_apps_from_another_window() {
    for missing in [9, 1, 2] {
        pinned_group_edits_with_missing_tiles(missing);
    }
}

fn pinned_group_edits_with_missing_tiles(missing: usize) {
    let (mut w, work) = with_work_profile();
    let personal = ProfileId::default_profile();
    let shared: Vec<_> = [work.as_str(), "home", "school", "lazy"]
        .into_iter()
        .map(ProfileId::new)
        .collect();
    let independent = ProfileId::new("independent");
    for id in shared.iter().skip(1).chain([&independent]) {
        let mut profile = Profile::new(id.clone(), id.as_str(), ardia_theme::ProfileColor::Plum, 0);
        profile.data_id = Some(personal.to_string());
        profile.share_top_apps = id != &independent;
        Arc::make_mut(&mut w.state.profiles).insert(id.clone(), Arc::new(profile));
        Arc::make_mut(&mut w.state.profile_order).push(id.clone());
    }
    share_top_apps(&mut w);
    let main = w.open();
    let other = w.open();
    for profile in shared.iter().take(3).chain([&independent]) {
        w.act(Action::SwitchProfile {
            window: main.clone(),
            profile: profile.clone(),
        });
    }
    for n in 0..4 {
        pin_tile(&mut w, &main, &format!("https://independent-{n}.example/"));
    }
    let independent_tiles = profile_tiles(&w.state, &main, &independent);
    w.act(Action::SwitchProfile {
        window: main.clone(),
        profile: personal.clone(),
    });
    let source_tiles: Vec<_> = (0..9)
        .map(|n| {
            let page = if n == 4 && missing == 1 { 0 } else { n };
            let tab = w.open_tab(&main, &format!("https://shared-{page}.example/"));
            w.set_pin(&tab, Some(TabPin::TILE));
            tab
        })
        .collect();
    w.act(Action::AddToTileFolder {
        tabs: source_tiles[1..4].to_vec(),
        onto: source_tiles[0].clone(),
        before: None,
    });
    let tabs: Vec<_> = (0..6)
        .map(|n| w.open_tab(&main, &format!("https://sidebar-{n}.example/")))
        .collect();
    let tile_layout = |s: &BrowserState, window: &WindowId, profile: &ProfileId| {
        s.windows[window]
            .tab_ids
            .iter()
            .map(|id| &s.tabs[id])
            .filter(|t| &t.profile_id == profile && t.pin.as_ref().is_some_and(TabPin::is_tile))
            .map(|t| (t.pin_key().to_owned(), t.pin.clone()))
            .collect::<Vec<_>>()
    };
    let expected = tile_layout(&w.state, &other, &personal);
    assert_eq!(expected.len(), 9);
    assert_eq!(
        expected
            .iter()
            .filter(|(_, pin)| pin.as_ref().and_then(TabPin::folder).is_some())
            .count(),
        4
    );
    assert_eq!(w.state.persisted.parked_pins[&shared[3]].tabs.len(), 9);
    for profile in shared.iter().take(3) {
        assert_eq!(tile_layout(&w.state, &main, profile), expected);
    }

    if missing == 2 {
        let absent: Vec<_> = w.state.windows[&other]
            .tab_ids
            .iter()
            .filter(|id| {
                expected[6..]
                    .iter()
                    .any(|(key, _)| w.state.tabs[*id].pin_key() == key)
            })
            .cloned()
            .collect();
        assert_eq!(absent.len(), 3);
        Arc::make_mut(Arc::make_mut(&mut w.state.windows).get_mut(&other).unwrap())
            .tab_ids
            .retain(|id| !absent.contains(id));
        for id in absent {
            Arc::make_mut(&mut w.state.tabs).shift_remove(&id);
        }
    }
    let source_tiles = &source_tiles[..missing];
    let windows = Arc::make_mut(&mut w.state.windows);
    Arc::make_mut(windows.get_mut(&main).unwrap())
        .tab_ids
        .retain(|id| !source_tiles.contains(id));
    let live = Arc::make_mut(&mut w.state.tabs);
    for id in source_tiles {
        live.shift_remove(id);
    }

    let group = w
        .act(Action::GroupTabs {
            tabs,
            name: "Six tabs".into(),
            pinned: true,
        })
        .group
        .unwrap();
    assert!(w.state.groups[&group].pin_key.is_none());
    let check_tiles = |state: &BrowserState| {
        assert_eq!(tile_layout(state, &other, &personal), expected);
        assert_eq!(tile_layout(state, &main, &personal), expected);
        for profile in shared.iter().take(3) {
            assert_eq!(tile_layout(state, &main, profile), expected);
        }
        assert_eq!(profile_tiles(state, &main, &independent), independent_tiles);
    };
    check_tiles(&w.state);
    assert_eq!(w.state.persisted.parked_pins[&shared[3]].tabs.len(), 9);
    w.act(Action::UpdateGroup {
        group,
        patch: ardia_state::GroupPatch {
            name: Some("Renamed".into()),
            ..Default::default()
        },
    });
    check_tiles(&w.state);
    assert!(
        w.state
            .groups
            .values()
            .any(|g| g.window_id == other && g.name == "Renamed")
    );
    w.act(Action::SwitchProfile {
        window: main.clone(),
        profile: shared[3].clone(),
    });
    assert_eq!(tile_layout(&w.state, &main, &shared[3]), expected);
    w.act(Action::SwitchProfile {
        window: main.clone(),
        profile: personal.clone(),
    });
    let tab_with_key = |state: &BrowserState, window: &WindowId, key: &str| {
        state.windows[window]
            .tab_ids
            .iter()
            .find(|id| state.tabs[*id].profile_id == personal && state.tabs[*id].pin_key() == key)
            .cloned()
            .unwrap()
    };
    w.act(Action::FocusWindow {
        window: other.clone(),
    });
    let missing_in_other = [0, 8].map(|i| tab_with_key(&w.state, &other, &expected[i].0));
    Arc::make_mut(Arc::make_mut(&mut w.state.windows).get_mut(&other).unwrap())
        .tab_ids
        .retain(|id| !missing_in_other.contains(id));
    for id in missing_in_other {
        Arc::make_mut(&mut w.state.tabs).shift_remove(&id);
    }
    let remove = tab_with_key(&w.state, &main, &expected[8].0);
    w.set_pin(&remove, None);
    assert_eq!(tile_layout(&w.state, &main, &personal), expected[..8]);
    assert_eq!(tile_layout(&w.state, &other, &personal), expected[..8]);
    for profile in &shared {
        assert_eq!(tile_layout(&w.state, &main, profile), expected[..8]);
    }
    let tiles = w.state.windows[&main]
        .tab_ids
        .iter()
        .filter(|id| {
            w.state.tabs[*id].profile_id == personal
                && w.state.tabs[*id].pin.as_ref().is_some_and(TabPin::is_tile)
        })
        .cloned()
        .collect();
    w.act(Action::PinTabs {
        tabs: tiles,
        pin: None,
    });
    for profile in std::iter::once(&personal).chain(&shared) {
        assert!(tile_layout(&w.state, &main, profile).is_empty());
    }
    assert!(tile_layout(&w.state, &other, &personal).is_empty());
    assert_eq!(
        profile_tiles(&w.state, &main, &independent),
        independent_tiles
    );
    check_invariants(&w.state);
}

#[test]
fn only_the_moved_sidebar_rows_can_override_a_stale_pin_type() {
    let a_url = "https://a.example/";
    let b_url = "https://b.example/";
    let mail_url = "https://mail.example/";
    let profile = ProfileId::default_profile();
    for edit in ["group", "move_b", "move_mail", "pin_mail", "drop_rows"] {
        let mut w = World::new();
        let main = w.open();
        let other = w.open();
        let a = w.open_tab(&main, a_url);
        let mail = w.open_tab(&main, mail_url);
        let b = w.open_tab(&main, b_url);
        w.act(Action::PinTabs {
            tabs: vec![a.clone(), mail.clone(), b.clone()],
            pin: Some(TabPin::Row),
        });
        w.act(Action::FocusWindow {
            window: main.clone(),
        });
        let stale = w.state.windows[&other]
            .tab_ids
            .iter()
            .find(|id| w.state.tabs[*id].pin_key() == w.state.tabs[&mail].pin_key())
            .unwrap()
            .clone();
        Arc::make_mut(Arc::make_mut(&mut w.state.tabs).get_mut(&stale).unwrap()).pin =
            Some(TabPin::TILE);
        let action = match edit {
            "group" => Action::GroupTabs {
                tabs: vec![a, b],
                name: "Both".into(),
                pinned: true,
            },
            "move_b" => Action::MoveTabs {
                tabs: vec![b],
                window: main.clone(),
                before: Some(a),
            },
            "drop_rows" => Action::DropPinnedRows {
                tabs: vec![a, mail],
                before: None,
            },
            "pin_mail" => Action::PinTabs {
                tabs: vec![mail],
                pin: Some(TabPin::Row),
            },
            _ => Action::MoveTabs {
                tabs: vec![mail],
                window: main.clone(),
                before: None,
            },
        };
        w.act(action);
        for window in [&main, &other] {
            let tiles = profile_tiles(&w.state, window, &profile);
            let rows: Vec<_> = w.state.windows[window]
                .tab_ids
                .iter()
                .map(|id| &w.state.tabs[id])
                .filter(|tab| tab.pin.as_ref().is_some_and(TabPin::is_row))
                .map(|tab| tab.url.as_str())
                .collect();
            if matches!(edit, "move_mail" | "pin_mail") {
                assert!(tiles.is_empty());
                assert_eq!(rows, [a_url, b_url, mail_url]);
            } else if edit == "drop_rows" {
                assert!(tiles.is_empty());
                assert_eq!(rows, [b_url, a_url, mail_url]);
            } else {
                assert_eq!(tiles, [mail_url], "{edit}");
                if edit == "move_b" {
                    assert_eq!(rows, [b_url, a_url]);
                } else {
                    let group = w
                        .state
                        .groups
                        .values()
                        .find(|g| &g.window_id == window && g.name == "Both")
                        .unwrap();
                    let urls: Vec<_> = group
                        .tab_ids
                        .iter()
                        .map(|t| w.state.tabs[t].url.as_str())
                        .collect();
                    assert_eq!(urls, [a_url, b_url]);
                }
            }
        }
        check_invariants(&w.state);
    }
}

#[test]
fn arranging_a_pinned_group_keeps_members_with_stale_tile_replicas() {
    let mut w = World::new();
    let main = w.open();
    let other = w.open();
    let mail = w.open_tab(&main, "https://mail.example/");
    let wiki = w.open_tab(&main, "https://wiki.example/");
    let group = w
        .act(Action::GroupTabs {
            tabs: vec![mail.clone(), wiki.clone()],
            name: "Both".into(),
            pinned: true,
        })
        .group
        .unwrap();
    w.act(Action::FocusWindow {
        window: main.clone(),
    });
    let copy = w
        .state
        .groups
        .values()
        .find(|g| g.window_id == other && g.name == "Both")
        .unwrap()
        .id
        .clone();
    let stale = w.state.groups[&copy].tab_ids[0].clone();
    Arc::make_mut(Arc::make_mut(&mut w.state.groups).get_mut(&copy).unwrap())
        .tab_ids
        .remove(0);
    Arc::make_mut(Arc::make_mut(&mut w.state.tabs).get_mut(&stale).unwrap()).pin =
        Some(TabPin::TILE);
    w.act(Action::ArrangeTabs {
        window: main.clone(),
        tabs: vec![wiki.clone(), mail.clone()],
        moved: vec![wiki, mail],
    });
    for window in [&main, &other] {
        assert!(profile_tiles(&w.state, window, &ProfileId::default_profile()).is_empty());
    }
    for id in [&group, &copy] {
        let urls: Vec<_> = w.state.groups[id]
            .tab_ids
            .iter()
            .map(|id| w.state.tabs[id].url.as_str())
            .collect();
        assert_eq!(urls, ["https://wiki.example/", "https://mail.example/"]);
    }
}

#[test]
fn unpinning_a_row_removes_only_its_stale_tile_replica() {
    let mut w = World::new();
    let main = w.open();
    let other = w.open();
    let mail = w.open_tab(&main, "https://mail.example/");
    w.set_pin(&mail, Some(TabPin::Row));
    pin_tile(&mut w, &main, "https://docs.example/");
    w.act(Action::ActivateTab { tab: mail.clone() });
    w.act(Action::FocusWindow {
        window: main.clone(),
    });
    let stale = w.state.windows[&other]
        .tab_ids
        .iter()
        .find(|id| w.state.tabs[*id].pin_key() == w.state.tabs[&mail].pin_key())
        .unwrap()
        .clone();
    Arc::make_mut(Arc::make_mut(&mut w.state.tabs).get_mut(&stale).unwrap()).pin =
        Some(TabPin::TILE);

    w.set_pin(&mail, None);

    let profile = ProfileId::default_profile();
    assert_eq!(w.state.windows[&main].active_tab_ids[&profile], mail);
    assert!(w.state.tabs[&mail].pin.is_none());
    for window in [&main, &other] {
        assert_eq!(
            profile_tiles(&w.state, window, &profile),
            ["https://docs.example/"]
        );
        assert!(
            w.state.windows[window]
                .tab_ids
                .iter()
                .all(|id| { !w.state.tabs[id].pin.as_ref().is_some_and(TabPin::is_row) })
        );
    }
    check_invariants(&w.state);
}

#[test]
fn converting_a_row_to_a_tile_keeps_its_metadata_over_stale_tile_copies() {
    let mut w = World::new();
    let main = w.open();
    let other = w.open();
    let row = w.open_tab(&main, "https://mail.example/");
    w.set_pin(&row, Some(TabPin::Row));
    let copies: Vec<_> = [&main, &other]
        .iter()
        .map(|window| {
            w.state.windows[*window]
                .tab_ids
                .iter()
                .find(|id| w.state.tabs[*id].pin.is_some())
                .unwrap()
                .clone()
        })
        .collect();
    let tabs = Arc::make_mut(&mut w.state.tabs);
    Arc::make_mut(tabs.get_mut(&row).unwrap()).custom_title = Some("Current row name".into());
    let stale = Arc::make_mut(tabs.get_mut(&copies[1]).unwrap());
    stale.pin = Some(TabPin::TILE);
    stale.custom_title = Some("Older tile name".into());
    w.set_pin(&row, Some(TabPin::TILE));
    for copy in copies {
        assert_eq!(
            w.state.tabs[&copy].custom_title.as_deref(),
            Some("Current row name")
        );
    }
}

#[test]
fn repairing_a_window_does_not_recreate_another_profiles_synced_unpin() {
    let (mut w, work) = with_work_profile();
    let main = w.open();
    let other = w.open();
    let personal = ProfileId::default_profile();
    share_top_apps(&mut w);
    pin_tile(&mut w, &main, "https://mail.example/");
    w.act(Action::SwitchProfile {
        window: main.clone(),
        profile: work.clone(),
    });
    w.act(Action::SwitchProfile {
        window: main.clone(),
        profile: personal.clone(),
    });
    let group_tab = w.open_tab(&main, "https://sidebar.example/");
    let find = |state: &BrowserState, profile: &ProfileId| {
        state.windows[&main]
            .tab_ids
            .iter()
            .find(|id| {
                let tab = &state.tabs[*id];
                &tab.profile_id == profile && tab.pin.as_ref().is_some_and(TabPin::is_tile)
            })
            .unwrap()
            .clone()
    };
    let work_pin = find(&w.state, &work);
    ardia_state::sync_writes::from_sync(|| w.set_pin(&work_pin, None));
    assert!(profile_tiles(&w.state, &main, &work).is_empty());
    let missing = find(&w.state, &personal);
    Arc::make_mut(Arc::make_mut(&mut w.state.windows).get_mut(&main).unwrap())
        .tab_ids
        .retain(|id| id != &missing);
    Arc::make_mut(&mut w.state.tabs).shift_remove(&missing);
    w.act(Action::GroupTabs {
        tabs: vec![group_tab],
        name: "Sidebar".into(),
        pinned: true,
    });
    assert_eq!(
        profile_tiles(&w.state, &main, &personal),
        ["https://mail.example/"]
    );
    assert_eq!(
        profile_tiles(&w.state, &other, &personal),
        ["https://mail.example/"]
    );
    assert!(profile_tiles(&w.state, &main, &work).is_empty());
    check_invariants(&w.state);
}

const MAIL: &str = "https://mail.example/";
const NEWS: &str = "https://news.example/";

struct Shared {
    w: World,
    window: WindowId,
    home: ProfileId,
    work: ProfileId,
    mail: String,
}

impl Shared {
    fn new(asleep: bool, windows: usize) -> Shared {
        let mut w = World::new();
        let home = w.default_profile();
        let work = w.create_profile("Work");
        w.act(Action::ShareProfileData {
            profile: work.clone(),
            with: home.clone(),
        });
        for profile in [home.clone(), work.clone()] {
            let patch = ProfilePatch {
                share_top_apps: Some(true),
                ..ProfilePatch::default()
            };
            w.act(Action::UpdateProfile { profile, patch });
        }
        let window = w.open();
        let other = w.order(&window)[0].clone();
        w.act(Action::Navigate {
            tab: other.clone(),
            input: "https://stay.example/".into(),
        });
        let tab = w.open_tab(&window, MAIL);
        w.set_pin(&tab, Some(TabPin::TILE));
        let mail = w.state.tabs[&tab].pin_key().to_owned();
        w.act(Action::ActivateTab { tab: other });
        for _ in 1..windows {
            w.open();
        }
        w.act(Action::FocusWindow {
            window: window.clone(),
        });
        if asleep {
            w.act(Action::SleepTabs { tabs: vec![tab] });
        }
        Shared {
            w,
            window,
            home,
            work,
            mail,
        }
    }

    fn mail_tile(&self, profile: &ProfileId) -> TabId {
        let mut tabs = self.w.state.tabs.values();
        let mine = |t: &&Arc<Tab>| t.profile_id == *profile && t.pin_key() == self.mail;
        tabs.find(mine).expect("a tile for Mail").id.clone()
    }

    fn set_aside(&self) -> bool {
        self.w.state.persisted.parked_pins.contains_key(&self.work)
    }

    fn missing(&self) -> Vec<String> {
        let s = &self.w.state;
        let mut out = Vec::new();
        for profile in [&self.home, &self.work] {
            let mut shown = false;
            for window in s.windows.values() {
                let mut tabs = window.tab_ids.iter().map(|id| &s.tabs[id]);
                if !tabs.clone().any(|t| t.profile_id == *profile) {
                    continue;
                }
                shown = true;
                let is_mail = |t: &&Arc<Tab>| t.profile_id == *profile && t.url == MAIL;
                let found: Vec<_> = tabs.by_ref().filter(is_mail).collect();
                let tile = |t: &&Arc<Tab>| t.pin == Some(TabPin::TILE) && t.pin_key() == self.mail;
                if found.len() != 1 || !found.iter().all(tile) {
                    out.push(format!("{} of {profile} in {}", found.len(), window.id));
                }
            }
            let parked = s.persisted.parked_pins.get(profile);
            if !shown && !parked.is_some_and(|p| p.tabs.iter().any(|t| t.id == self.mail)) {
                out.push(format!("{profile}, shown nowhere"));
            }
        }
        out
    }

    fn pinned_anywhere(&self) -> bool {
        let s = &self.w.state;
        let mut parks = s.persisted.parked_pins.values();
        s.tabs
            .values()
            .any(|t| t.is_pinned() && t.pin_key() == self.mail)
            || parks.any(|p| p.tabs.iter().any(|t| t.id == self.mail))
    }
}

struct Way {
    name: &'static str,
    behind: bool,
    front_in_work: &'static str,
    prepare: fn(&mut Shared),
    arrive: fn(&mut Shared),
}

const fn way(name: &'static str, behind: bool, arrive: fn(&mut Shared)) -> Way {
    Way {
        name,
        behind,
        front_in_work: NEWS,
        prepare: nothing,
        arrive,
    }
}

fn nothing(_: &mut Shared) {}

fn close_news_and_its_window(s: &mut Shared, action: impl Fn(&World, TabId) -> Action) {
    let opened = s.w.act(Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(s.work.clone()),
        url: Some(NEWS.into()),
        frame: None,
    });
    let window = opened.window.expect("a window");
    s.w.open_tab(&window, "https://other.example/");
    let mut tabs = s.w.state.tabs.values();
    let news = tabs.find(|t| t.url == NEWS).expect("the page").id.clone();
    s.w.act(action(&s.w, news));
    s.w.act(Action::CloseWindow { window });
    s.w.act(Action::FocusWindow {
        window: s.window.clone(),
    });
}

fn plain_tab(s: &mut Shared) -> TabId {
    let (window, home) = (s.window.clone(), s.home.clone());
    s.w.tab_in(&window, &home, NEWS)
}

const WAYS: [Way; 9] = [
    way("a tab opened behind", true, |s| {
        s.w.tab_in(&s.window, &s.work, NEWS);
    }),
    way("a tab sync opens", true, |s| {
        ardia_state::sync_writes::from_sync(|| s.w.tab_in(&s.window, &s.work, NEWS));
    }),
    way("a tab opened in front", false, |s| {
        let tab = NewTab {
            url: Some(NEWS.into()),
            profile: Some(s.work.clone()),
            ..NewTab::default()
        };
        let window = s.window.clone();
        s.w.act(Action::NewTab { window, tab });
    }),
    Way {
        prepare: |s| {
            close_news_and_its_window(s, |_, tab| Action::CloseTabs {
                tabs: vec![tab],
                last_closes_window: false,
            });
        },
        ..way("a closed tab reopened", false, |s| {
            let mut closed = s.w.state.closed.tabs.iter();
            let id = closed
                .find(|c| c.tab.url == NEWS)
                .expect("listed")
                .id
                .clone();
            let window = Some(s.window.clone());
            s.w.act(Action::RestoreClosed { id, window });
        })
    },
    way("a tab from a window on Work that closes", false, |s| {
        let window = s.window.clone();
        close_news_and_its_window(s, |_, tab| Action::MoveTabs {
            tabs: vec![tab],
            window: window.clone(),
            before: None,
        });
    }),
    Way {
        front_in_work: MAIL,
        ..way("a tab moved to Work, after the pins", true, |s| {
            let tab = plain_tab(s);
            s.w.act(Action::MoveTabsToProfile {
                tabs: vec![tab],
                profile: s.work.clone(),
                before: None,
                background: true,
            });
        })
    },
    way("a group moved to Work", true, |s| {
        let tabs = vec![plain_tab(s)];
        let (name, pinned) = ("Reading".to_owned(), false);
        let made = s.w.act(Action::GroupTabs { tabs, name, pinned });
        s.w.act(Action::MoveGroupToProfile {
            group: made.group.expect("a group"),
            profile: s.work.clone(),
            background: true,
            place: None,
        });
    }),
    way("a tab in a container of Work", false, |s| {
        let containers = &s.w.state.profiles[&s.work].containers;
        let container = containers.first().map(|c| c.id.clone());
        s.w.act(Action::OpenInContainer {
            profile: s.work.clone(),
            container,
            window: Some(s.window.clone()),
            url: Some(NEWS.into()),
            new_window: false,
        });
    }),
    way("a saved layout with a tab of Work", false, |s| {
        let tab = LayoutTab {
            url: NEWS.into(),
            profile: Some(s.work.clone()),
            ..LayoutTab::default()
        };
        let layout = SavedLayout {
            tabs: vec![tab],
            ..SavedLayout::default()
        };
        s.w.act(Action::RestoreLayout {
            window: s.window.clone(),
            layout: Box::new(layout),
            close_others: false,
        });
    }),
];

#[test]
fn a_tab_that_arrives_in_a_profile_no_window_shows_keeps_its_shared_top_apps() {
    let mut wrong = Vec::new();
    for way in &WAYS {
        for asleep in [false, true] {
            for windows in 1..=3 {
                let case = format!("{}, Mail asleep {asleep}, {windows} windows", way.name);
                let mut s = Shared::new(asleep, windows);
                (way.prepare)(&mut s);
                assert!(s.set_aside(), "{case}: Work's Top Apps are set aside");
                assert_eq!(s.missing(), Vec::<String>::new(), "{case}: before");
                let closed = s.w.state.closed.tabs.len();
                let holding = |s: &Shared| {
                    let tabs = s.w.state.tabs.values();
                    tabs.filter(|t| t.page.has_page()).count()
                };
                let pages = holding(&s);
                (way.arrive)(&mut s);
                check_invariants(&s.w.state);
                let missing = s.missing();
                if !missing.is_empty() {
                    wrong.push(format!("{case}: Mail is missing, {missing:?}"));
                } else {
                    assert!(!s.set_aside(), "{case}: Work's Top Apps are in the window");
                    assert!(s.w.state.closed.tabs.len() <= closed + 1, "{case}");
                    let copy = s.mail_tile(&s.work);
                    let kind = &s.w.state.tabs[&copy].page.kind;
                    assert_eq!(*kind, PageKind::Asleep, "{case}: Mail stays asleep in Work");
                    assert!(holding(&s) <= pages + 1, "{case}: only the new tab loads");
                }
                if way.behind {
                    let front = s.w.active_url(&s.window);
                    assert_eq!(front, "https://stay.example/", "{case}: nothing moves");
                }
                s.w.act(Action::SwitchProfile {
                    window: s.window.clone(),
                    profile: s.work.clone(),
                });
                let front = s.w.active_url(&s.window);
                if front != way.front_in_work {
                    wrong.push(format!("{case}: {front} is in front in Work"));
                }
                if missing.is_empty() && !s.missing().is_empty() {
                    wrong.push(format!("{case}: Mail is missing after a switch"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_shared_top_app_really_unpinned_is_gone_everywhere_whenever_a_tab_arrives() {
    let mut wrong = Vec::new();
    for way in &WAYS {
        for windows in 1..=3 {
            for order in ["before", "after", "after, in Work"] {
                let case = format!("{}, unpinned {order}, {windows} windows", way.name);
                let mut s = Shared::new(false, windows);
                (way.prepare)(&mut s);
                if order != "before" {
                    (way.arrive)(&mut s);
                    if !s.missing().is_empty() {
                        wrong.push(format!("{case}: Mail is already gone"));
                        continue;
                    }
                }
                let profile = if order == "after, in Work" {
                    &s.work
                } else {
                    &s.home
                };
                let tile = s.mail_tile(profile);
                s.w.set_pin(&tile, None);
                if order == "before" {
                    (way.arrive)(&mut s);
                }
                for profile in [s.work.clone(), s.home.clone()] {
                    if s.pinned_anywhere() {
                        wrong.push(format!("{case}: Mail is back"));
                    }
                    let window = s.window.clone();
                    s.w.act(Action::SwitchProfile { window, profile });
                }
                check_invariants(&s.w.state);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_top_app_unpinned_after_sharing_starts_does_not_come_back_from_its_set_aside_copy() {
    let mut s = Shared::new(false, 1);
    let share = |s: &mut Shared, on: bool| {
        let patch = ProfilePatch {
            share_top_apps: Some(on),
            ..ProfilePatch::default()
        };
        let profile = s.work.clone();
        s.w.act(Action::UpdateProfile { profile, patch });
    };
    share(&mut s, false);
    s.w.tab_in(&s.window, &s.work, NEWS);
    assert!(s.set_aside(), "Work isn't sharing, so its pins wait");
    share(&mut s, true);
    let tile = s.mail_tile(&s.home);
    s.w.set_pin(&tile, None);
    for profile in [s.work.clone(), s.home.clone()] {
        let window = s.window.clone();
        s.w.act(Action::SwitchProfile { window, profile });
        assert!(!s.pinned_anywhere(), "Mail stays unpinned");
    }
    check_invariants(&s.w.state);
}
fn pins_per_window(s: &Shared, profile: &ProfileId) -> Vec<Vec<String>> {
    let state = &s.w.state;
    let windows = state.window_order.iter().map(|id| &state.windows[id]);
    windows
        .map(|window| {
            let tabs = window.tab_ids.iter().map(|id| &state.tabs[id]);
            let pinned = tabs
                .filter(|t| t.profile_id == *profile && state.in_pinned_container(t.id.as_str()));
            let mut homes: Vec<_> = pinned.map(|t| t.pin_home().to_owned()).collect();
            homes.sort_unstable();
            homes
        })
        .collect()
}

#[test]
fn a_top_app_that_arrives_with_a_tab_joins_the_shared_ones() {
    const CHAT: &str = "https://chat.example/";
    for windows in 1..=3 {
        let mut s = Shared::new(false, windows);
        let tile = LayoutTab {
            url: CHAT.into(),
            profile: Some(s.work.clone()),
            pin: Some(LayoutPin::Tile),
            pinned_url: Some(CHAT.into()),
            ..LayoutTab::default()
        };
        let layout = SavedLayout {
            tabs: vec![tile],
            ..SavedLayout::default()
        };
        s.w.act(Action::RestoreLayout {
            window: s.window.clone(),
            layout: Box::new(layout),
            close_others: false,
        });
        let both = [CHAT.to_owned(), MAIL.to_owned()];
        assert_eq!(pins_per_window(&s, &s.work)[0], both, "{windows} windows");
        for pins in pins_per_window(&s, &s.home) {
            assert_eq!(pins, both, "{windows} windows");
        }
        check_invariants(&s.w.state);
    }
}

#[test]
fn every_pin_of_the_profile_comes_along_once_in_each_window() {
    let mut wrong = Vec::new();
    for windows in 1..=3 {
        for arrives_in in 1..=windows {
            let case = format!("{windows} windows, tabs in {arrives_in}");
            let mut s = Shared::new(false, windows);
            let opened = s.w.act(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: Some(s.work.clone()),
                url: Some("https://row.example/".into()),
                frame: None,
            });
            let there = opened.window.expect("a window");
            let row = s.w.active(&there);
            s.w.set_pin(&row, Some(TabPin::Row));
            let member = s.w.open_tab(&there, "https://folder.example/");
            s.w.act(Action::GroupTabs {
                tabs: vec![member],
                name: "Folder".into(),
                pinned: true,
            });
            s.w.act(Action::CloseWindow { window: there });
            assert!(s.set_aside(), "{case}");
            let before = s.w.state.clone();
            let order = before.window_order.clone();
            let mut next = before.clone();
            for (n, window) in order.iter().take(arrives_in).enumerate() {
                let id = TabId::new(format!("arrives-{n}"));
                let (window, work) = (window.clone(), s.work.clone());
                let tab = Tab::new(id.clone(), window.clone(), work, NEWS, s.w.now);
                Arc::make_mut(&mut next.tabs).insert(id.clone(), Arc::new(tab));
                let windows = Arc::make_mut(&mut next.windows);
                let window = windows.get_mut(&window).expect("the window");
                Arc::make_mut(window).tab_ids.push(id);
            }
            s.w.state = next.settled_after(&before, s.w.now, &s.w.ids);
            check_invariants(&s.w.state);
            let homes = ["https://folder.example/", MAIL, "https://row.example/"];
            for (n, pins) in pins_per_window(&s, &s.work).iter().enumerate() {
                let want: &[&str] = if n < arrives_in { &homes } else { &[] };
                if pins != want {
                    wrong.push(format!("{case}: window {n} has {pins:?} in Work"));
                }
            }
            for (n, pins) in pins_per_window(&s, &s.home).iter().enumerate() {
                if pins != &[MAIL] {
                    wrong.push(format!("{case}: window {n} has {pins:?} in Personal"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

const LETTER: &str = "https://mail.example/read/7";

impl Shared {
    fn wrong_places(&self) -> Vec<String> {
        let s = &self.w.state;
        let mut out = Vec::new();
        for profile in [&self.home, &self.work] {
            let mut shown = false;
            for window in s.windows.values() {
                let tabs = window.tab_ids.iter().map(|id| &s.tabs[id]);
                let mine: Vec<_> = tabs.filter(|t| t.profile_id == *profile).collect();
                if mine.is_empty() {
                    continue;
                }
                shown = true;
                let mails = mine.iter().filter(|t| t.url.starts_with(MAIL));
                let pins: Vec<_> = mails.map(|t| t.pin.as_ref().map(TabPin::is_tile)).collect();
                if pins != [Some(true)] {
                    out.push(format!("{profile} in {}: {pins:?}", window.id));
                }
            }
            let mut parks = s.persisted.parked_pins.get(profile).into_iter();
            if !shown && !parks.any(|p| p.tabs.iter().any(|t| t.id == self.mail)) {
                out.push(format!("{profile}, shown nowhere"));
            }
        }
        out
    }
}

#[test]
fn a_shared_top_app_moved_to_another_profile_stays_one_everywhere() {
    let mut wrong = Vec::new();
    for how in ["background", "foreground", "drag"] {
        for target in ["hidden", "in the window", "in its own window"] {
            for others in ["another tab", "nothing else", "a tile folder"] {
                for asleep in [false, true] {
                    if asleep && others == "nothing else" {
                        continue;
                    }
                    for windows in 1..=3 {
                        let case = format!(
                            "{how}, Work {target}, {others}, asleep {asleep}, {windows} windows"
                        );
                        let mut s = Shared::new(false, windows);
                        let (window, home, work) =
                            (s.window.clone(), s.home.clone(), s.work.clone());
                        let first = s.w.active(&window);
                        match target {
                            "in the window" => drop(s.w.tab_in(&window, &work, NEWS)),
                            "in its own window" => drop(s.w.act(Action::OpenWindow {
                                kind: WindowKind::Main,
                                profile: Some(work.clone()),
                                url: Some(NEWS.into()),
                                frame: None,
                            })),
                            _ => {}
                        }
                        let here = |s: &Shared| {
                            let ids = s.w.state.windows[&window].tab_ids.iter();
                            let mut tabs = ids.map(|id| &s.w.state.tabs[id]);
                            let mail = tabs.find(|t| t.profile_id == home && t.pin_key() == s.mail);
                            mail.expect("Mail in Personal").id.clone()
                        };
                        if others == "a tile folder" {
                            let chat = s.w.open_tab(&window, "https://chat.example/");
                            s.w.set_pin(&chat, Some(TabPin::TILE));
                            s.w.act(Action::AddToTileFolder {
                                tabs: vec![chat],
                                onto: here(&s),
                                before: None,
                            });
                        }
                        let mail = here(&s);
                        s.w.act(Action::ActivateTab { tab: mail });
                        let mail = s.w.active(&window);
                        let url = Some(LETTER.to_owned());
                        s.w.act(Action::UpdatePage {
                            tab: mail.clone(),
                            update: PageUpdate {
                                url,
                                ..PageUpdate::default()
                            },
                        });
                        if others == "nothing else" {
                            s.w.close(&[&first]);
                        } else if asleep {
                            s.w.act(Action::ActivateTab { tab: first });
                        }
                        if asleep {
                            let tabs = vec![mail.clone()];
                            s.w.act(Action::SleepTabs { tabs });
                        }
                        assert_eq!(s.wrong_places(), Vec::<String>::new(), "{case}: before");
                        let kind = &s.w.state.tabs[&mail].page.kind;
                        assert_eq!(*kind == PageKind::Asleep, asleep, "{case}: before");
                        let before = s.w.state.clone();
                        let action = if how == "drag" {
                            Action::DropTabsInProfile {
                                tabs: vec![mail.clone()],
                                profile: work.clone(),
                                before: None,
                                lane: ProfileLane::Tile,
                            }
                        } else {
                            Action::MoveTabsToProfile {
                                tabs: vec![mail.clone()],
                                profile: work.clone(),
                                before: None,
                                background: how == "background",
                            }
                        };
                        let made = s.w.act(action.clone()).tab;
                        check_invariants(&s.w.state);
                        for (id, w) in before.windows.iter().filter(|(id, _)| **id != window) {
                            let now = &s.w.state.windows[id];
                            let order = |state: &BrowserState, ids: &[TabId]| {
                                let name = |t: &TabId| state.tabs[t].pin_key().to_owned();
                                ids.iter().map(name).collect::<Vec<_>>()
                            };
                            let (had, has) =
                                (order(&before, &w.tab_ids), order(&s.w.state, &now.tab_ids));
                            let reorders = how == "drag" && others == "a tile folder";
                            if had != has && !reorders {
                                wrong.push(format!("{case}: {id} was {had:?}, is {has:?}"));
                            }
                            if now.active_tab() != w.active_tab()
                                || now.tab_ids.len() != w.tab_ids.len()
                            {
                                wrong.push(format!("{case}: {id} shows something else"));
                            }
                            for tab in &w.tab_ids {
                                let (was, is) = (&before.tabs[tab], s.w.state.tabs.get(tab));
                                if is.is_none_or(|is| is != was) {
                                    wrong.push(format!("{case}: {id} had {was:?}, has {is:?}"));
                                }
                            }
                        }
                        let tiles = |id: &WindowId, profile: &ProfileId| {
                            let tabs = s.w.state.windows[id].tab_ids.iter();
                            let mine = tabs
                                .map(|t| &s.w.state.tabs[t])
                                .filter(|t| t.profile_id == *profile);
                            let tiles = mine.filter(|t| t.pin.is_some());
                            tiles
                                .map(|t| (t.pin_key().to_owned(), t.pin.clone()))
                                .collect::<Vec<_>>()
                        };
                        let shared = tiles(&window, &work);
                        for id in s.w.state.windows.keys() {
                            for profile in [&home, &work] {
                                let here = tiles(id, profile);
                                if !here.is_empty() && here != shared {
                                    wrong.push(format!(
                                        "{case}: {profile} in {id} has {here:?}, Work {shared:?}"
                                    ));
                                }
                            }
                        }
                        for place in s.wrong_places() {
                            wrong.push(format!("{case}: {place}"));
                        }
                        let lost = lost_for_good(&before, &action, &s.w.state, s.w.now);
                        if !lost.is_empty() {
                            wrong.push(format!("{case}: lost {lost:?}"));
                        }
                        let copy = made.map(|id| s.w.state.tabs[&id].clone());
                        if copy.is_none_or(|t| t.profile_id != work || t.window_id != window) {
                            wrong.push(format!("{case}: the result isn't the copy in Work"));
                        }
                        let front = s.w.state.tabs[&s.w.active(&window)].clone();
                        let seen = (&front.profile_id, front.url.as_str(), front.page.has_page());
                        let right = match how {
                            "background" => {
                                s.w.active(&window)
                                    == before.active_tab(window.as_str()).unwrap().id
                            }
                            _ if !asleep => seen == (&work, LETTER, true),
                            _ => front.profile_id == work && front.pin_key() == s.mail,
                        };
                        if how != "background" && !asleep {
                            let same = front.id == mail && front.page == before.tabs[&mail].page;
                            let left = &s.w.state.tabs[&here(&s)];
                            let greyed = matches!(left.page.kind, PageKind::Frozen { .. });
                            if !same || !greyed || left.url != LETTER {
                                wrong.push(format!("{case}: the page didn't come along"));
                            }
                        }
                        if !right {
                            wrong.push(format!("{case}: in front is {seen:?}"));
                        }
                        let tile = s.mail_tile(&work);
                        s.w.set_pin(&tile, None);
                        for profile in [home.clone(), work.clone()] {
                            let window = window.clone();
                            s.w.act(Action::SwitchProfile { window, profile });
                        }
                        if s.pinned_anywhere() {
                            wrong.push(format!("{case}: really unpinned, and still there"));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

#[test]
fn a_shared_top_app_takes_the_page_it_is_on_whatever_pinned_tabs_open_at() {
    for home_first in [false, true] {
        let mut s = Shared::new(false, 2);
        s.w.set_setting("pinnedTabsReopenAtPinnedUrl", home_first);
        let (window, work) = (s.window.clone(), s.work.clone());
        let mine = |t: &&Arc<Tab>| t.window_id == window && t.pin_key() == s.mail;
        let mail = s.w.state.tabs.values().find(mine).expect("Mail").id.clone();
        s.w.act(Action::ActivateTab { tab: mail });
        let mail = s.w.active(&window);
        let update = PageUpdate {
            url: Some(LETTER.into()),
            ..PageUpdate::default()
        };
        let tab = mail.clone();
        s.w.act(Action::UpdatePage { tab, update });
        s.w.act(Action::MoveTabsToProfile {
            tabs: vec![mail.clone()],
            profile: work.clone(),
            before: None,
            background: false,
        });
        assert_eq!(s.w.active(&window), mail, "the live tab itself");
        assert_eq!(s.w.active_url(&window), LETTER, "opens home {home_first}");
        assert_eq!(s.w.state.tabs[&mail].profile_id, work);
        check_invariants(&s.w.state);
    }
}

#[test]
fn a_shared_top_app_the_other_profile_keeps_as_a_row_or_in_a_folder_is_not_doubled() {
    let mut wrong = Vec::new();
    for keeps in ["row", "folder"] {
        for how in ["background", "foreground", "drag"] {
            let case = format!("Work keeps it in a {keeps}, {how}");
            let mut s = Shared::new(false, 1);
            let (window, home, work) = (s.window.clone(), s.home.clone(), s.work.clone());
            s.w.act(Action::SwitchProfile {
                window: window.clone(),
                profile: work.clone(),
            });
            s.w.tab_in(&window, &work, NEWS);
            let copy = s.mail_tile(&work);
            if keeps == "row" {
                s.w.set_pin(&copy, Some(TabPin::Row));
            } else {
                let other = s.w.tab_in(&window, &work, "https://other.example/");
                let folder = s.w.act(Action::GroupTabs {
                    tabs: vec![other],
                    name: "Folder".into(),
                    pinned: true,
                });
                s.w.act(Action::DropIntoGroup {
                    group: folder.group.expect("a folder"),
                    tabs: vec![copy],
                });
            }
            s.w.act(Action::SwitchProfile {
                window: window.clone(),
                profile: home.clone(),
            });
            let mails = |s: &Shared, profile: &ProfileId| {
                let tabs = s.w.state.tabs.values();
                let mine = tabs.filter(|t| t.profile_id == *profile && t.url == MAIL);
                mine.cloned().collect::<Vec<_>>()
            };
            let plain = mails(&s, &home).first().map(|t| t.id.clone());
            let tab = plain.unwrap_or_else(|| s.w.open_tab(&window, MAIL));
            s.w.set_pin(&tab, Some(TabPin::TILE));
            let there = mails(&s, &work);
            let key = s.w.state.tabs[&tab].pin_key().to_owned();
            let same = there
                .iter()
                .any(|t| t.pin_key() == key && t.pin != Some(TabPin::TILE));
            assert!(
                same,
                "{case}: Work has it under the same key, {key} {there:?}"
            );
            let before = there.len();
            s.w.act(if how == "drag" {
                Action::DropTabsInProfile {
                    tabs: vec![tab],
                    profile: work.clone(),
                    before: None,
                    lane: ProfileLane::Tile,
                }
            } else {
                Action::MoveTabsToProfile {
                    tabs: vec![tab],
                    profile: work.clone(),
                    before: None,
                    background: how == "background",
                }
            });
            for profile in [home.clone(), work.clone()] {
                let window = window.clone();
                s.w.act(Action::SwitchProfile { window, profile });
                let now = mails(&s, &work).len();
                if now != before {
                    wrong.push(format!("{case}: {before} before, {now} after"));
                }
                if mails(&s, &home).len() != 1 {
                    wrong.push(format!("{case}: Personal has {}", mails(&s, &home).len()));
                }
            }
            check_invariants(&s.w.state);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn only_the_shared_top_app_of_several_moved_tabs_stays() {
    for background in [true, false] {
        let mut s = Shared::new(false, 2);
        let (window, home, work) = (s.window.clone(), s.home.clone(), s.work.clone());
        let page = s.w.open_tab(&window, NEWS);
        let ids = s.w.order(&window);
        let mine = |id: &TabId| s.w.state.tabs[id].pin_key() == s.mail;
        let mail = ids.iter().find(|id| mine(id)).expect("Mail").clone();
        s.w.act(Action::MoveTabsToProfile {
            tabs: vec![mail.clone(), page.clone()],
            profile: work.clone(),
            before: None,
            background,
        });
        assert_eq!(s.wrong_places(), Vec::<String>::new());
        assert_eq!(s.w.state.tabs[&mail].profile_id, home);
        assert_eq!(s.w.state.tabs[&page].profile_id, work);
        check_invariants(&s.w.state);
    }
}

#[test]
fn a_top_app_moved_to_a_profile_that_does_not_share_really_moves() {
    for how in ["background", "foreground", "drag"] {
        for shares_data in [false, true] {
            let case = format!("{how}, the same data {shares_data}");
            let mut s = Shared::new(false, 1);
            let (window, home) = (s.window.clone(), s.home.clone());
            let other = s.w.create_profile("Other");
            if shares_data {
                s.w.act(Action::ShareProfileData {
                    profile: other.clone(),
                    with: home.clone(),
                });
            }
            let mail = s.mail_tile(&home);
            let tabs = vec![mail.clone()];
            let profile = other.clone();
            s.w.act(if how == "drag" {
                Action::DropTabsInProfile {
                    tabs,
                    profile,
                    before: None,
                    lane: ProfileLane::Tile,
                }
            } else {
                Action::MoveTabsToProfile {
                    tabs,
                    profile,
                    before: None,
                    background: how == "background",
                }
            });
            let state = &s.w.state;
            let mails = state.tabs.values().filter(|t| t.url == MAIL);
            let mails: Vec<_> = mails.map(|t| (&t.id, &t.profile_id, &t.pin)).collect();
            let moved = (&mail, &other, &Some(TabPin::TILE));
            assert_eq!(mails, [moved], "{case}: the tab itself, and only there");
            assert_eq!(state.tabs[&mail].window_id, window, "{case}");
            check_invariants(state);
        }
    }
}

#[test]
fn a_move_names_the_live_top_app_even_if_its_page_was_in_another_window() {
    let mut s = Shared::new(false, 2);
    let (window, home, work) = (s.window.clone(), s.home.clone(), s.work.clone());
    let there = s.w.state.window_order.iter().find(|id| **id != window);
    let there = there.expect("a second window").clone();
    let tile_in = |s: &Shared, window: &WindowId| {
        let mut tabs = s.w.state.tabs.values();
        let tile =
            tabs.find(|t| t.window_id == *window && t.profile_id == home && t.pin_key() == s.mail);
        tile.expect("Mail").id.clone()
    };
    for place in [&window, &there] {
        let tab = tile_in(&s, place);
        s.w.act(Action::ActivateTab { tab });
    }
    let live = s.w.active(&there);
    s.w.act(Action::UpdatePage {
        tab: live.clone(),
        update: PageUpdate {
            url: Some(LETTER.into()),
            ..PageUpdate::default()
        },
    });
    let greyed = tile_in(&s, &window);
    assert_ne!(greyed, live, "the page is in the other window");
    let made = s.w.act(Action::MoveTabsToProfile {
        tabs: vec![greyed],
        profile: work.clone(),
        before: None,
        background: false,
    });
    assert_eq!(
        s.w.active(&window),
        live,
        "the live tab comes to this window"
    );
    assert_eq!(s.w.active_url(&window), LETTER);
    assert_eq!(s.w.state.tabs[&live].profile_id, work);
    assert_eq!(made.tab, Some(live), "and it is the result");
    check_invariants(&s.w.state);
}

#[test]
fn a_page_moves_as_an_ordinary_tab_if_the_other_profile_keeps_the_app_elsewhere() {
    for keeps in ["row", "folder"] {
        for there in ["asleep", "open at home", "on its own page"] {
            for reading in [LETTER, MAIL] {
                let case = format!("{keeps}, {there}, moved from {reading}");
                let mut s = Shared::new(false, 1);
                let (window, home, work) = (s.window.clone(), s.home.clone(), s.work.clone());
                let show = |s: &mut Shared, profile: &ProfileId| {
                    let (window, profile) = (window.clone(), profile.clone());
                    s.w.act(Action::SwitchProfile { window, profile });
                };
                let load = |s: &mut Shared, tab: &TabId, url: &str| {
                    let tab = tab.clone();
                    s.w.act(Action::ActivateTab { tab });
                    let tab = s.w.active(&window);
                    let url = Some(url.to_owned());
                    let update = PageUpdate {
                        url,
                        ..PageUpdate::default()
                    };
                    s.w.act(Action::UpdatePage { tab, update });
                    s.w.active(&window)
                };
                show(&mut s, &work);
                let news = s.w.tab_in(&window, &work, NEWS);
                let copy = s.mail_tile(&work);
                if keeps == "row" {
                    s.w.set_pin(&copy, Some(TabPin::Row));
                } else {
                    let other = s.w.tab_in(&window, &work, "https://other.example/");
                    let folder = s.w.act(Action::GroupTabs {
                        tabs: vec![other],
                        name: "Folder".into(),
                        pinned: true,
                    });
                    s.w.act(Action::DropIntoGroup {
                        group: folder.group.expect("a folder"),
                        tabs: vec![copy.clone()],
                    });
                }
                let draft = "https://mail.example/draft";
                let own = if there == "on its own page" {
                    draft
                } else {
                    MAIL
                };
                let row = load(&mut s, &copy, own);
                s.w.act(Action::ActivateTab { tab: news });
                if there == "asleep" {
                    let tabs = vec![row.clone()];
                    s.w.act(Action::SleepTabs { tabs });
                }
                show(&mut s, &home);
                let mut tabs = s.w.state.tabs.values();
                let plain = tabs.find(|t| t.profile_id == home && t.url == MAIL);
                let plain = plain.map(|t| t.id.clone());
                let mail = plain.unwrap_or_else(|| s.w.open_tab(&window, MAIL));
                s.w.set_pin(&mail, Some(TabPin::TILE));
                let mail = load(&mut s, &mail, reading);
                let was = s.w.state.tabs[&row].clone();
                assert_eq!(was.page.has_page(), there != "asleep", "{case}: before");
                assert_eq!(was.pin_key(), s.w.state.tabs[&mail].pin_key(), "{case}");
                let moved = s.w.act(Action::MoveTabsToProfile {
                    tabs: vec![mail.clone()],
                    profile: work.clone(),
                    before: None,
                    background: false,
                });
                let state = &s.w.state;
                let front = s.w.active(&window);
                assert_eq!(moved.tab.as_ref(), Some(&front), "{case}");
                let tiles = state
                    .tabs
                    .values()
                    .filter(|t| t.profile_id == home && t.pin == Some(TabPin::TILE));
                let tiles: Vec<_> = tiles.map(|t| t.url.as_str()).collect();
                assert_eq!(tiles, [MAIL], "{case}: Mail stays a Top App in Personal");
                let now = &state.tabs[&row];
                assert_eq!((&now.url, &now.pin), (&was.url, &was.pin), "{case}");
                assert!(state.in_pinned_container(row.as_str()), "{case}");
                if reading == LETTER {
                    assert_eq!(now.page, was.page, "{case}: its own page isn't touched");
                    assert_eq!(front, mail, "{case}: the tab with the letter itself");
                    let letter = &state.tabs[&mail];
                    assert_eq!(letter.profile_id, work, "{case}");
                    assert!(letter.page.has_page() && letter.pin.is_none(), "{case}");
                    let letters = state.tabs.values().filter(|t| t.url == LETTER);
                    assert_eq!(letters.count(), 1, "{case}: the letter is there once");
                    s.w.close(&[&mail]);
                    let next = &s.w.state.tabs[&s.w.active(&window)];
                    assert_eq!(next.profile_id, work, "{case}: closing it stays in Work");
                    check_invariants(&s.w.state);
                    continue;
                } else {
                    assert_eq!(front, row, "{case}: no page to take along");
                }
                check_invariants(state);
            }
        }
    }
}

#[test]
fn a_page_open_in_another_window_stays_there_if_the_other_profile_keeps_the_app_as_a_row() {
    let mut s = Shared::new(false, 2);
    let (window, home, work) = (s.window.clone(), s.home.clone(), s.work.clone());
    let there = s.w.state.window_order.iter().find(|id| **id != window);
    let there = there.expect("a second window").clone();
    let show = |s: &mut Shared, profile: &ProfileId| {
        let (window, profile) = (window.clone(), profile.clone());
        s.w.act(Action::SwitchProfile { window, profile });
    };
    show(&mut s, &work);
    s.w.tab_in(&window, &work, NEWS);
    let copy = s.mail_tile(&work);
    s.w.set_pin(&copy, Some(TabPin::Row));
    show(&mut s, &home);
    let mut tabs = s.w.state.tabs.values();
    let plain = tabs.find(|t| t.window_id == window && t.profile_id == home && t.url == MAIL);
    let mail = plain.expect("the open Mail").id.clone();
    s.w.set_pin(&mail, Some(TabPin::TILE));
    let key = s.w.state.tabs[&mail].pin_key().to_owned();
    assert_eq!(s.w.state.tabs[&copy].pin_key(), key, "the same app");
    let tile_in = |s: &Shared, window: &WindowId| {
        let mut tabs = s.w.state.tabs.values();
        let mine =
            |t: &&Arc<Tab>| t.window_id == *window && t.profile_id == home && t.pin_key() == key;
        tabs.find(mine).expect("Mail").id.clone()
    };
    for place in [&window, &there] {
        let tab = tile_in(&s, place);
        s.w.act(Action::ActivateTab { tab });
    }
    let live = s.w.active(&there);
    let url = Some(LETTER.to_owned());
    s.w.act(Action::UpdatePage {
        tab: live.clone(),
        update: PageUpdate {
            url,
            ..PageUpdate::default()
        },
    });
    let before = s.w.state.clone();
    let action = Action::MoveTabsToProfile {
        tabs: vec![tile_in(&s, &window)],
        profile: work.clone(),
        before: None,
        background: false,
    };
    s.w.act(action.clone());
    assert_eq!(s.w.active(&window), copy, "the row opens");
    assert_eq!(s.w.active(&there), live, "the letter stays in front there");
    assert_eq!(s.w.state.tabs[&live].page, before.tabs[&live].page);
    assert_eq!(s.w.state.tabs[&live].url, LETTER);
    let lost = lost_for_good(&before, &action, &s.w.state, s.w.now);
    assert!(lost.is_empty(), "{lost:?}");
    check_invariants(&s.w.state);
}

const CHAT: &str = "https://chat.example/";

struct Bringing {
    s: Shared,
    chat: TabId,
}

impl Bringing {
    fn new(windows: usize, sharing: usize, personal_shown: bool) -> Bringing {
        let mut s = Shared::new(false, windows);
        for n in 2..sharing {
            let profile = s.w.create_profile(&format!("Shared {n}"));
            s.w.act(Action::ShareProfileData {
                profile: profile.clone(),
                with: s.home.clone(),
            });
            let patch = ProfilePatch {
                share_top_apps: Some(true),
                ..ProfilePatch::default()
            };
            s.w.act(Action::UpdateProfile { profile, patch });
        }
        let away = s.w.create_profile("Away");
        if !personal_shown {
            let old = s.w.state.window_order.clone();
            for _ in 0..windows {
                let opened = s.w.act(Action::OpenWindow {
                    kind: WindowKind::Main,
                    profile: Some(away.clone()),
                    url: Some("https://away.example/".into()),
                    frame: None,
                });
                s.window = opened.window.expect("a window");
            }
            for window in old.iter().cloned() {
                s.w.act(Action::CloseWindow { window });
            }
        }
        let chat = s.w.tab_in(&s.window, &away, CHAT);
        s.w.set_pin(&chat, Some(TabPin::TILE));
        Bringing { s, chat }
    }

    fn other_window(&self) -> WindowId {
        let mut order = self.s.w.state.window_order.iter();
        let other = order.find(|id| **id != self.s.window);
        other.expect("a second window").clone()
    }

    fn orders(&self) -> Vec<(String, Vec<String>)> {
        let state = &self.s.w.state;
        let mut out = Vec::new();
        for profile in state.profiles.values().filter(|p| p.share_top_apps) {
            for window in state.windows.values() {
                let tabs = window.tab_ids.iter().map(|id| &state.tabs[id]);
                let mine = tabs.filter(|t| t.profile_id == profile.id);
                let tiles = mine.filter(|t| t.pin == Some(TabPin::TILE));
                let homes: Vec<_> = tiles.map(|t| t.pin_home().to_owned()).collect();
                if !homes.is_empty() {
                    out.push((format!("{} in {}", profile.name, window.id), homes));
                }
            }
            if let Some(park) = state.persisted.parked_pins.get(&profile.id) {
                let homes = park.tabs.iter().map(|t| t.snapshot.url.clone());
                out.push((format!("{} set aside", profile.name), homes.collect()));
            }
        }
        out
    }

    fn places(&self, url: &str) -> Vec<(String, usize)> {
        let state = &self.s.w.state;
        let sharing = state.profiles.values().filter(|p| p.share_top_apps);
        let mut out = Vec::new();
        for profile in sharing {
            let mut shown = false;
            for window in state.windows.values() {
                let tabs = window.tab_ids.iter().map(|id| &state.tabs[id]);
                let mine: Vec<_> = tabs.filter(|t| t.profile_id == profile.id).collect();
                if !mine.is_empty() {
                    shown = true;
                    let tiles = mine.iter().filter(|t| t.pin == Some(TabPin::TILE));
                    let tiles = tiles.filter(|t| t.pin_home() == url).count();
                    out.push((format!("{} in {}", profile.name, window.id), tiles));
                }
            }
            if !shown {
                let aside = state.persisted.parked_pins.get(&profile.id);
                let aside = aside.into_iter().flat_map(|park| &park.tabs);
                let tiles = aside.filter(|t| t.snapshot.url == url).count();
                out.push((format!("{} set aside", profile.name), tiles));
            }
        }
        out
    }
}

fn layout_with_chat(window: WindowId, work: &ProfileId) -> Action {
    let tile = LayoutTab {
        url: CHAT.into(),
        profile: Some(work.clone()),
        pin: Some(LayoutPin::Tile),
        pinned_url: Some(CHAT.into()),
        ..LayoutTab::default()
    };
    let layout = SavedLayout {
        tabs: vec![tile],
        ..SavedLayout::default()
    };
    Action::RestoreLayout {
        window,
        layout: Box::new(layout),
        close_others: false,
    }
}

#[test]
fn a_top_app_brought_into_a_sharing_profile_reaches_every_other_one() {
    let mut wrong = Vec::new();
    for how in ["menu", "background", "drop", "layout"] {
        for work_in in ["another window", "this window", "no window"] {
            for windows in 2..=3 {
                for sharing in 2..=3 {
                    for personal_shown in [true, false] {
                        let case = format!(
                            "{how}, Work in {work_in}, {windows} windows, {sharing} sharing, Personal shown {personal_shown}"
                        );
                        let mut b = Bringing::new(windows, sharing, personal_shown);
                        let (window, work) = (b.s.window.clone(), b.s.work.clone());
                        let other = b.other_window();
                        match work_in {
                            "another window" => drop(b.s.w.tab_in(&other, &work, NEWS)),
                            "this window" => drop(b.s.w.tab_in(&window, &work, NEWS)),
                            _ => {}
                        }
                        let mail = b.places(MAIL);
                        assert!(mail.iter().all(|(_, n)| *n == 1), "{case}: {mail:?}");
                        let tabs = vec![b.chat.clone()];
                        let profile = work.clone();
                        b.s.w.act(match how {
                            "drop" => Action::DropTabsInProfile {
                                tabs,
                                profile,
                                before: None,
                                lane: ProfileLane::Tile,
                            },
                            "layout" => layout_with_chat(window.clone(), &work),
                            _ => Action::MoveTabsToProfile {
                                tabs,
                                profile,
                                before: None,
                                background: how == "background",
                            },
                        });
                        check_invariants(&b.s.w.state);
                        for url in [CHAT, MAIL] {
                            let places = b.places(url);
                            if places.iter().any(|(_, n)| *n != 1) {
                                wrong.push(format!("{case}: {url} {places:?}"));
                            }
                        }
                        let orders = b.orders();
                        if orders.iter().any(|(_, homes)| *homes != orders[0].1) {
                            wrong.push(format!("{case}: not in one order, {orders:?}"));
                        }
                        let tabs = b.s.w.state.tabs.values();
                        let mut tiles = tabs.filter(|t| {
                            t.profile_id == work && t.pin_home() == CHAT && t.is_pinned()
                        });
                        let tile = tiles.next().expect("Chat in Work").id.clone();
                        b.s.w.set_pin(&tile, None);
                        let places = b.places(CHAT);
                        if places.iter().any(|(_, n)| *n != 0) {
                            wrong.push(format!("{case}: unpinned, and still {places:?}"));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

#[test]
fn a_window_that_only_lacks_top_apps_never_takes_one_out_or_brings_one_back() {
    for step in ["a tab behind", "a new window", "a reopened window"] {
        for unpinned in [false, true] {
            let mut b = Bringing::new(2, 3, true);
            let work = b.s.work.clone();
            let other = b.other_window();
            b.s.w.tab_in(&other, &work, NEWS);
            let open = Action::OpenWindow {
                kind: WindowKind::Main,
                profile: Some(work.clone()),
                url: Some("https://old.example/".into()),
                frame: None,
            };
            let old = b.s.w.act(open.clone()).window.expect("a window");
            b.s.w.act(Action::CloseWindow { window: old });
            if unpinned {
                let tile = b.s.mail_tile(&work);
                b.s.w.set_pin(&tile, None);
            }
            match step {
                "a tab behind" => drop(b.s.w.tab_in(&b.s.window.clone(), &work, LETTER)),
                "a new window" => drop(b.s.w.act(open)),
                _ => {
                    let closed = b.s.w.state.closed.windows.last().expect("listed");
                    let id = closed.id.clone();
                    b.s.w.act(Action::RestoreClosed { id, window: None });
                }
            }
            let places = b.places(MAIL);
            let want = usize::from(!unpinned);
            let right = places.iter().all(|(_, n)| *n == want);
            assert!(right, "{step}, unpinned {unpinned}: {places:?}");
            check_invariants(&b.s.w.state);
        }
    }
}

#[test]
fn a_page_the_profiles_already_have_is_not_doubled_by_another_top_app_for_it() {
    for personal in ["shown", "set aside"] {
        for work_keeps in ["a row", "a Top App"] {
            let case = format!("Personal {personal}, Work keeps {work_keeps}");
            let mut b = Bringing::new(2, 2, true);
            let (home, work) = (b.s.home.clone(), b.s.work.clone());
            let away = b.s.w.state.tabs[&b.chat].profile_id.clone();
            let mut window = b.s.window.clone();
            let mut other = b.other_window();
            b.s.w.tab_in(&other, &work, NEWS);
            if work_keeps == "a row" && personal == "shown" {
                let copy = b.s.mail_tile(&work);
                b.s.w.set_pin(&copy, Some(TabPin::Row));
                let mut tabs = b.s.w.state.tabs.values();
                let plain = tabs.find(|t| t.profile_id == home && t.url == MAIL);
                let plain = plain.expect("Mail in Personal").id.clone();
                b.s.w.set_pin(&plain, Some(TabPin::TILE));
            }
            if personal == "set aside" {
                let old = b.s.w.state.window_order.clone();
                let mut open = |profile: &ProfileId| {
                    let opened = b.s.w.act(Action::OpenWindow {
                        kind: WindowKind::Main,
                        profile: Some(profile.clone()),
                        url: Some(NEWS.into()),
                        frame: None,
                    });
                    opened.window.expect("a window")
                };
                (window, other) = (open(&away), open(&work));
                for window in old.iter().cloned() {
                    b.s.w.act(Action::CloseWindow { window });
                }
                let aside = &b.s.w.state.persisted.parked_pins;
                assert!(aside.contains_key(&home), "{case}: before");
                if work_keeps == "a row" {
                    let copy = b.s.mail_tile(&work);
                    let tabs = Arc::make_mut(&mut b.s.w.state.tabs);
                    let copy = Arc::make_mut(tabs.get_mut(&copy).expect("the copy"));
                    copy.pin = Some(TabPin::Row);
                }
            }
            let row = |b: &Bringing| {
                let state = &b.s.w.state;
                let tabs = state.windows[&other].tab_ids.iter().map(|t| &state.tabs[t]);
                let rows = tabs.filter(|t| t.pin == Some(TabPin::Row) && t.pin_home() == MAIL);
                rows.count()
            };
            let had = (b.places(MAIL), row(&b));
            let tab = b.s.w.tab_in(&window, &away, MAIL);
            b.s.w.set_pin(&tab, Some(TabPin::TILE));
            b.s.w.act(Action::MoveTabsToProfile {
                tabs: vec![tab],
                profile: work,
                before: None,
                background: true,
            });
            check_invariants(&b.s.w.state);
            let personal = |places: Vec<(String, usize)>| {
                let places = places.into_iter();
                let mine = places.filter(|(place, _)| place.starts_with("Personal"));
                mine.collect::<Vec<_>>()
            };
            let (places, rows) = had;
            let places = personal(places);
            assert!(places.iter().all(|(_, n)| *n == 1), "{case}: {places:?}");
            assert_eq!(personal(b.places(MAIL)), places, "{case}");
            assert_eq!(row(&b), rows, "{case}: the row stays");
        }
    }
}

#[test]
fn loading_a_saved_session_passes_no_top_app_on() {
    let mut b = Bringing::new(1, 2, true);
    let (window, work) = (b.s.window.clone(), b.s.work.clone());
    b.s.w.tab_in(&window, &work, NEWS);
    let copy = b.s.mail_tile(&work);
    b.s.w.set_pin(&copy, Some(TabPin::Row));
    let own = b.s.w.tab_in(&window, &work, CHAT);
    let tabs = Arc::make_mut(&mut b.s.w.state.tabs);
    let own = Arc::make_mut(tabs.get_mut(&own).expect("the tab"));
    own.pin = Some(TabPin::TILE);
    own.pinned_url = Some(CHAT.into());
    let before = b.places(CHAT);
    b.s.w.state = crate::common::reloaded(&b.s.w.state, b.s.w.now + 1);
    assert_eq!(
        b.places(CHAT),
        before,
        "what was apart stays as it was saved"
    );
}
const GARDEN: &str = "https://garden.example/";

impl Shared {
    fn page_in(&self, window: &WindowId, profile: &ProfileId, url: &str) -> Option<TabId> {
        let state = &self.w.state;
        let mut ids = state.windows[window].tab_ids.iter();
        let is_it = |t: &Tab| t.profile_id == *profile && t.url == url;
        ids.find(|id| is_it(&state.tabs[*id])).cloned()
    }

    fn work_keeps_mail_as(&mut self, there: &WindowId, keeps: &str) {
        if keeps == "a Top App" {
            return;
        }
        let (home, work, window) = (self.home.clone(), self.work.clone(), self.window.clone());
        let copy = self.page_in(there, &work, MAIL).expect("Work's Mail");
        if keeps == "a row" {
            self.w.act(Action::DropTabsInProfile {
                tabs: vec![copy],
                profile: work,
                before: None,
                lane: ProfileLane::Row,
            });
        } else {
            let other = self.w.tab_in(there, &work, "https://other.example/");
            let made = self.w.act(Action::GroupTabs {
                tabs: vec![other],
                name: "Folder".into(),
                pinned: true,
            });
            self.w.act(Action::DropIntoGroup {
                group: made.group.expect("a folder"),
                tabs: vec![copy],
            });
        }
        let mail = self.page_in(&window, &home, MAIL);
        let mail = mail.unwrap_or_else(|| self.w.tab_in(&window, &home, MAIL));
        self.w.set_pin(&mail, Some(TabPin::TILE));
    }

    fn close_by_its_last_tab(&mut self, window: &WindowId) {
        let home = self.home.clone();
        let last = self.w.tab_in(window, &home, "https://last.example/");
        self.w.act(Action::ActivateTab { tab: last });
        let state = &self.w.state;
        let ids = state.windows[window].tab_ids.iter().cloned();
        let (pins, tabs) = ids.partition(|id| state.tabs[id].is_pinned());
        let _ = self.w.try_act(Action::SleepTabs { tabs: pins });
        self.w.act(Action::CloseTabs {
            tabs,
            last_closes_window: true,
        });
    }
}

impl Bringing {
    fn without_chat(windows: usize, sharing: usize) -> (Bringing, WindowId) {
        let mut b = Bringing::new(windows, sharing, true);
        b.s.w.set_pin(&b.chat, None);
        b.s.w.act(Action::CloseTabs {
            tabs: vec![b.chat.clone()],
            last_closes_window: false,
        });
        let opened = b.s.w.act(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: Some(b.s.work.clone()),
            url: Some(NEWS.into()),
            frame: None,
        });
        (b, opened.window.expect("a window"))
    }

    fn order_in(&self, profile: &str) -> Vec<Vec<String>> {
        let mut mine = self.orders();
        mine.retain(|(place, _)| place.starts_with(profile));
        let mut orders: Vec<_> = mine.into_iter().map(|(_, homes)| homes).collect();
        orders.dedup();
        orders
    }

    fn count_in(&self, profile: &str, url: &str) -> Vec<usize> {
        let mut places = self.places(url);
        places.retain(|(place, _)| place.starts_with(profile));
        places.into_iter().map(|(_, count)| count).collect()
    }
}

#[test]
fn a_profile_whose_last_window_closes_keeps_the_top_apps_it_had() {
    let mut wrong = Vec::new();
    for keeps in ["a row", "a folder", "a Top App"] {
        for (sharing, windows) in [(2, 1), (2, 2), (3, 1), (3, 2)] {
            for by_tab in [false, true] {
                let case = format!(
                    "Work keeps {keeps}, {sharing} profiles, {windows} windows, by the last tab {by_tab}"
                );
                let (mut b, there) = Bringing::without_chat(windows, sharing);
                let (home, work, window) = (b.s.home.clone(), b.s.work.clone(), b.s.window.clone());
                b.s.work_keeps_mail_as(&there, keeps);
                let garden = b.s.w.tab_in(&window, &home, GARDEN);
                b.s.w.set_pin(&garden, Some(TabPin::TILE));
                let own = vec![vec![MAIL.to_owned(), GARDEN.to_owned()]];
                assert_eq!(b.order_in("Personal"), own, "{case}: before");
                let mut mine = b.s.w.state.window_order.to_vec();
                mine.retain(|id| *id != there);
                for window in mine {
                    if by_tab {
                        b.s.close_by_its_last_tab(&window);
                    } else {
                        let window = window.clone();
                        b.s.w.act(Action::CloseWindow { window });
                    }
                    assert!(!b.s.w.state.windows.contains_key(&window), "{case}: closed");
                }
                let mut expect = |b: &Bringing, when: &str, want: &[Vec<String>]| {
                    if b.order_in("Personal") != want {
                        wrong.push(format!("{case}, {when}: {:?}", b.order_in("Personal")));
                    }
                };
                let closed = b.s.w.state.clone();
                expect(&b, "closed", &own);
                b.s.w.state = crate::common::reloaded(&closed, b.s.w.now + 1);
                expect(&b, "restarted", &own);
                b.s.w.act(Action::OpenWindow {
                    kind: WindowKind::Main,
                    profile: Some(home.clone()),
                    url: Some("https://again.example/".into()),
                    frame: None,
                });
                expect(&b, "a new window", &own);
                let in_work = usize::from(keeps == "a Top App");
                assert_eq!(b.count_in("Work", MAIL), [in_work], "{case}: Work");
                b.s.w.state = closed.clone();
                let garden = b.s.page_in(&there, &work, GARDEN).expect("Work's Garden");
                b.s.w.set_pin(&garden, None);
                expect(&b, "Garden unpinned in Work", &[vec![MAIL.to_owned()]]);
                if keeps == "a row" {
                    b.s.w.state = closed;
                    let row = b.s.page_in(&there, &work, MAIL).expect("Work's row");
                    b.s.w.set_pin(&row, None);
                    expect(&b, "Work's own row unpinned", &own);
                }
                check_invariants(&b.s.w.state);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn only_mail_in_its_window() -> (Bringing, WindowId, TabId) {
    let (mut b, there) = Bringing::without_chat(1, 2);
    let (home, window) = (b.s.home.clone(), b.s.window.clone());
    let mail = b.s.page_in(&window, &home, MAIL).expect("Mail");
    let mut tabs = b.s.w.order(&window);
    tabs.retain(|id| *id != mail);
    b.s.w.act(Action::ActivateTab { tab: mail.clone() });
    b.s.w.act(Action::CloseTabs {
        tabs,
        last_closes_window: false,
    });
    (b, there, mail)
}

#[test]
fn a_top_app_moved_out_of_a_window_that_stays_open_is_kept_by_the_others() {
    for (background, kept) in [(false, 1), (true, 0)] {
        let (mut b, there, mail) = only_mail_in_its_window();
        let away = b.s.w.state.profiles.values().find(|p| p.name == "Away");
        let away = away.expect("Away").id.clone();
        b.s.w.act(Action::MoveTabsToProfile {
            tabs: vec![mail],
            profile: away,
            before: None,
            background,
        });
        let state = &b.s.w.state;
        assert!(state.windows.contains_key(&b.s.window) && state.windows.contains_key(&there));
        for profile in ["Personal", "Work"] {
            let have = b.count_in(profile, MAIL);
            assert_eq!(have, [kept], "in the background {background}: {profile}");
        }
        check_invariants(state);
    }
}

#[test]
fn a_profile_that_leaves_its_window_without_closing_it_still_gets_the_shared_top_apps() {
    let (mut b, there, mail) = only_mail_in_its_window();
    let tabs = Arc::make_mut(&mut b.s.w.state.tabs);
    Arc::make_mut(tabs.get_mut(&mail).expect("Mail")).pin = None;
    let away = b.s.w.state.profiles.values().find(|p| p.name == "Away");
    let away = away.expect("Away").id.clone();
    b.s.w.act(Action::MoveTabsToProfile {
        tabs: vec![mail],
        profile: away,
        before: None,
        background: false,
    });
    assert!(b.s.w.state.windows.contains_key(&b.s.window));
    assert!(b.s.w.state.windows.contains_key(&there));
    assert_eq!(b.count_in("Personal", MAIL), [1]);
}

#[test]
fn a_top_app_moved_into_little_ardia_stays_set_aside_for_its_profile() {
    let (mut b, _, mail) = only_mail_in_its_window();
    let little = b.s.w.act(Action::OpenWindow {
        kind: WindowKind::LittleArdia,
        profile: Some(b.s.home.clone()),
        url: Some("https://little.example/".into()),
        frame: None,
    });
    b.s.w.act(Action::MoveTab {
        tab: mail,
        window: little.window.expect("Little Ardia"),
        index: 0,
    });
    let state = &b.s.w.state;
    assert!(!state.windows.contains_key(&b.s.window), "it was the last");
    let aside = &state.persisted.parked_pins[&b.s.home].tabs;
    assert!(aside.iter().any(|t| t.snapshot.url == MAIL), "{aside:?}");
}

#[test]
fn a_step_that_closes_the_window_and_moves_its_top_app_takes_it_from_nobody() {
    for step in ["torn off", "into Work's window", "with the whole window"] {
        let (mut b, there, mail) = only_mail_in_its_window();
        b.s.w.act(match step {
            "torn off" => Action::TearOffTabs {
                tabs: vec![mail],
                frame: None,
            },
            "into Work's window" => Action::MoveTab {
                tab: mail,
                window: there,
                index: 0,
            },
            _ => Action::MoveTabs {
                tabs: b.s.w.order(&b.s.window),
                window: there,
                before: None,
            },
        });
        for profile in ["Personal", "Work"] {
            let have = b.count_in(profile, MAIL);
            assert!(
                have.iter().all(|n| *n == 1),
                "{step}: {profile} has {have:?}"
            );
        }
        check_invariants(&b.s.w.state);
    }
}

#[test]
fn a_shared_top_app_dropped_in_another_profiles_pinned_tabs_shows_its_page() {
    for windows in 2..=3 {
        for dropped_in in 1..windows {
            for page in [MAIL, LETTER] {
                let case = format!("{windows} windows, dropped in {dropped_in}, Work on {page}");
                let mut s = Shared::new(false, windows);
                let (home, work) = (s.home.clone(), s.work.clone());
                let order = s.w.state.window_order.to_vec();
                for window in &order {
                    s.w.tab_in(window, &work, NEWS);
                }
                let there = &order[dropped_in];
                for window in order.iter().filter(|window| *window != there) {
                    let mail = s.page_in(window, &home, MAIL).expect("Mail");
                    s.w.act(Action::ActivateTab { tab: mail });
                }
                let tab = s.page_in(there, &work, MAIL).expect("Work's Mail");
                s.w.act(Action::ActivateTab { tab });
                let live = s.w.active(there);
                let url = Some(page.to_owned());
                s.w.act(Action::UpdatePage {
                    tab: live.clone(),
                    update: PageUpdate {
                        url,
                        ..PageUpdate::default()
                    },
                });
                s.w.act(Action::SwitchProfile {
                    window: there.clone(),
                    profile: home.clone(),
                });
                s.w.act(Action::DropTabsInProfile {
                    tabs: vec![live.clone()],
                    profile: home.clone(),
                    before: None,
                    lane: ProfileLane::Row,
                });
                let front = s.w.active(there);
                let state = &s.w.state;
                let shown = &state.tabs[&front];
                assert_eq!(shown.profile_id, home, "{case}");
                assert_eq!(shown.pin, Some(TabPin::Row), "{case}");
                assert!(
                    shown.page.has_page(),
                    "{case}: the page is where it was dropped"
                );
                let greyed = PageKind::Frozen { holder: front };
                for window in order.iter().filter(|window| *window != there) {
                    let other = &state.tabs[&s.w.active(window)];
                    assert_eq!(other.page.kind, greyed, "{case}: {window}");
                }
                let left = &state.tabs[&live];
                assert!(
                    left.page.has_page() && left.url == page,
                    "{case}: Work's page"
                );
                check_invariants(state);
            }
        }
    }
}
struct Moving {
    s: Shared,
    mail: TabId,
}

impl Moving {
    fn new(work_keeps: &str, page: &str, sleep: &str) -> Moving {
        let mut s = Shared::new(false, 1);
        let (home, work, window) = (s.home.clone(), s.work.clone(), s.window.clone());
        s.w.tab_in(&window, &work, NEWS);
        s.work_keeps_mail_as(&window, work_keeps);
        let mail = s.page_in(&window, &home, MAIL).expect("Mail");
        s.w.act(Action::ActivateTab { tab: mail });
        let mail = s.w.active(&window);
        s.go_to(&mail, page);
        let front = s.w.tab_in(&window, &home, "https://front.example/");
        s.w.act(Action::ActivateTab { tab: front });
        match sleep {
            "asleep" => drop(s.w.act(Action::SleepTabs {
                tabs: vec![mail.clone()],
            })),
            "restarted" => s.w.state = crate::common::reloaded(&s.w.state, s.w.now + 1),
            _ => {}
        }
        Moving { s, mail }
    }

    fn move_to_work(&mut self, background: bool) {
        self.s.w.act(Action::MoveTabsToProfile {
            tabs: vec![self.mail.clone()],
            profile: self.s.work.clone(),
            before: None,
            background,
        });
        check_invariants(&self.s.w.state);
    }

    fn pins(&self, profile: &ProfileId) -> Vec<Arc<Tab>> {
        let tabs = self.s.w.state.tabs.values();
        let mail = tabs.filter(|t| t.profile_id == *profile && t.pin_home() == MAIL);
        mail.filter(|t| t.pin.is_some()).cloned().collect()
    }

    fn open_pages(&self) -> usize {
        let tabs = self.s.w.state.tabs.values();
        tabs.filter(|t| t.page.has_page()).count()
    }
}

impl Shared {
    fn go_to(&mut self, tab: &TabId, page: &str) {
        self.w.act(Action::UpdatePage {
            tab: tab.clone(),
            update: PageUpdate {
                url: Some(page.into()),
                ..PageUpdate::default()
            },
        });
    }
}

#[test]
fn a_sleeping_top_app_takes_its_page_along_as_an_awake_one_does() {
    for work_keeps in ["a row", "a Top App"] {
        for sleep in ["awake", "asleep", "restarted"] {
            let case = format!("Work keeps {work_keeps}, Mail is {sleep}");
            let mut m = Moving::new(work_keeps, LETTER, sleep);
            let (home, work, window) = (m.s.home.clone(), m.s.work.clone(), m.s.window.clone());
            let before = m.open_pages();
            m.move_to_work(false);
            let front = &m.s.w.state.tabs[&m.s.w.active(&window)];
            assert_eq!(
                (&front.profile_id, front.url.as_str()),
                (&work, LETTER),
                "{case}"
            );
            assert!(front.page.has_page(), "{case}");
            let (mine, theirs) = (m.pins(&home), m.pins(&work));
            assert_eq!(
                (mine.len(), theirs.len()),
                (1, 1),
                "{case}: both stay pinned"
            );
            assert_eq!(mine[0].pin, Some(TabPin::TILE), "{case}");
            if work_keeps == "a row" {
                assert_eq!(
                    (mine[0].url.as_str(), front.pin.as_ref()),
                    (MAIL, None),
                    "{case}"
                );
                assert_eq!(mine[0].page.has_page(), sleep == "awake", "{case}");
            } else {
                let holder = front.id.clone();
                assert_eq!(mine[0].page.kind, PageKind::Frozen { holder }, "{case}");
            }
            let woken = usize::from(sleep != "awake");
            let inbox = usize::from(work_keeps == "a row" && sleep == "awake");
            assert_eq!(m.open_pages(), before + woken + inbox, "{case}: loads");
        }
    }
}

#[test]
fn a_move_wakes_no_page_that_would_not_come_along() {
    for work_keeps in ["a row", "a Top App"] {
        let mut home_page = Moving::new(work_keeps, MAIL, "asleep");
        let mut behind = Moving::new(work_keeps, LETTER, "asleep");
        let mut dragged = Moving::new(work_keeps, LETTER, "asleep");
        let pages = [&home_page, &behind, &dragged].map(Moving::open_pages);
        home_page.move_to_work(false);
        behind.move_to_work(true);
        dragged.s.w.act(Action::DropTabsInProfile {
            tabs: vec![dragged.mail.clone()],
            profile: dragged.s.work.clone(),
            before: None,
            lane: ProfileLane::Tile,
        });
        for (m, page) in [(&home_page, MAIL), (&behind, LETTER), (&dragged, LETTER)] {
            let mine = m.pins(&m.s.home);
            assert_eq!(mine.len(), 1, "{work_keeps}, {page}");
            assert_eq!(
                (mine[0].url.as_str(), &mine[0].page.kind),
                (page, &PageKind::Asleep)
            );
        }
        assert_eq!(
            [&home_page, &behind, &dragged].map(Moving::open_pages),
            pages
        );
    }
}

#[test]
fn a_page_open_in_works_own_mail_stays_when_a_sleeping_one_moves_there() {
    const OTHER: &str = "https://mail.example/write";
    for work_keeps in ["a row", "a Top App"] {
        let mut m = Moving::new(work_keeps, LETTER, "asleep");
        let (home, work, window) = (m.s.home.clone(), m.s.work.clone(), m.s.window.clone());
        let own = m.pins(&work)[0].id.clone();
        m.s.w.act(Action::ActivateTab { tab: own.clone() });
        m.s.go_to(&own, OTHER);
        m.s.w.act(Action::SwitchProfile {
            window: window.clone(),
            profile: home.clone(),
        });
        m.move_to_work(false);
        let kept = &m.s.w.state.tabs[&own];
        assert!(kept.page.has_page() && kept.url == OTHER, "{work_keeps}");
        let front = &m.s.w.state.tabs[&m.s.w.active(&window)];
        if work_keeps == "a row" {
            assert_eq!(front.url, LETTER);
        } else {
            assert_eq!(front.id, own);
            assert_eq!(m.pins(&home)[0].page.kind, PageKind::Asleep);
        }
    }
}

#[test]
fn of_several_moved_top_apps_only_those_that_come_along_are_woken() {
    let sites = ["https://one.example/", "https://two.example/"];
    for (work_keeps, mail_last, sleep) in [
        ("a row", false, true),
        ("a row", true, true),
        ("a row", false, false),
        ("a Top App", false, true),
        ("a Top App", true, true),
        ("a Top App", false, false),
    ] {
        let case = format!("Work keeps {work_keeps}, Mail last {mail_last}, asleep {sleep}");
        let mut m = Moving::new(work_keeps, LETTER, "awake");
        let (home, work, window) = (m.s.home.clone(), m.s.work.clone(), m.s.window.clone());
        let mut tabs = vec![m.mail.clone()];
        for site in sites {
            let tab = m.s.w.tab_in(&window, &home, site);
            m.s.w.set_pin(&tab, Some(TabPin::TILE));
            m.s.go_to(&tab, &format!("{site}deep"));
            tabs.push(tab);
        }
        if mail_last {
            tabs.rotate_left(1);
        }
        let front = m.s.w.tab_in(&window, &home, "https://front.example/");
        m.s.w.act(Action::ActivateTab { tab: front });
        if sleep {
            m.s.w.act(Action::SleepTabs { tabs: tabs.clone() });
        }
        let pages: Vec<String> = tabs
            .iter()
            .map(|t| m.s.w.state.tabs[t].url.clone())
            .collect();
        let before = m.open_pages();
        m.s.w.act(Action::MoveTabsToProfile {
            tabs: tabs.clone(),
            profile: work.clone(),
            before: None,
            background: false,
        });
        check_invariants(&m.s.w.state);
        let shown = &m.s.w.state.tabs[&m.s.w.active(&window)];
        assert_eq!(
            (&shown.profile_id, &shown.url),
            (&work, &pages[2]),
            "{case}"
        );
        assert!(shown.page.has_page(), "{case}");
        let mut woken = 0;
        for (n, tab) in tabs.iter().enumerate() {
            let taken_out = work_keeps == "a row" && *tab == m.mail;
            let comes = taken_out || n == 2;
            let now = &m.s.w.state.tabs[tab];
            assert_eq!(now.profile_id == work, comes, "{case}, tab {n}");
            assert_eq!(now.page.has_page(), comes || !sleep, "{case}, tab {n}");
            woken += usize::from(if sleep { comes } else { taken_out });
        }
        assert_eq!(m.open_pages(), before + woken, "{case}: loads");
    }
}

fn saved_before(s: &mut Shared, tab: &TabId) {
    let page = &mut Arc::make_mut(Arc::make_mut(&mut s.w.state.tabs).get_mut(tab).unwrap()).page;
    page.wake = Some(ardia_state::model::restore_id(&TabId::new("tab-before")));
}

#[test]
fn a_sleeping_top_app_from_a_reopened_window_moves_with_its_saved_history() {
    for work_keeps in ["a row", "a Top App"] {
        for sleep in ["asleep", "restarted"] {
            let mut m = Moving::new(work_keeps, LETTER, sleep);
            saved_before(&mut m.s, &m.mail);
            m.move_to_work(false);
            let front = &m.s.w.state.tabs[&m.s.w.active(&m.s.window)];
            assert_eq!((&front.profile_id, front.url.as_str()), (&m.s.work, LETTER));
            let saved = front.page.pending_restore();
            assert_eq!(
                saved,
                Some("tab-before"),
                "Work keeps {work_keeps}, {sleep}"
            );
        }
    }
}

#[test]
fn a_moved_sleeping_tab_keeps_its_saved_history_only_with_the_same_data() {
    let mut s = Shared::new(false, 1);
    let own_data = s.w.create_profile("Own data");
    let (home, window) = (s.home.clone(), s.window.clone());
    let front = s.w.active(&window);
    for (profile, saved) in [(s.work.clone(), Some("tab-before")), (own_data, None)] {
        for way in ["in front", "in the background", "dragged"] {
            let tab = s.w.tab_in(&window, &home, "https://plain.example/page");
            s.w.act(Action::ActivateTab { tab: front.clone() });
            s.w.act(Action::SleepTabs {
                tabs: vec![tab.clone()],
            });
            saved_before(&mut s, &tab);
            let (tabs, before, profile) = (vec![tab.clone()], None, profile.clone());
            s.w.act(if way == "dragged" {
                let lane = ProfileLane::List(None);
                Action::DropTabsInProfile {
                    tabs,
                    profile: profile.clone(),
                    before,
                    lane,
                }
            } else {
                let background = way == "in the background";
                Action::MoveTabsToProfile {
                    tabs,
                    profile: profile.clone(),
                    before,
                    background,
                }
            });
            check_invariants(&s.w.state);
            let moved = &s.w.state.tabs[&tab];
            assert_eq!(moved.profile_id, profile, "{way}");
            assert_eq!(moved.page.pending_restore(), saved, "{way}, to {profile}");
        }
    }
}
