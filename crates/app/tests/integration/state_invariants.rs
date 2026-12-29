use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use app::sync_engine::adapters::pinned::PIN_TAB;
use app::sync_engine::adapters::pinned::area::pinned_blocks;
use app::sync_engine::adapters::pinned::extract::pinned_values;
use app::{AppCoordinator, CoordinatorConfig};
use engine::{BrowserEngine, MockBrowserEngine};
use state::actions::{Action, GroupPatch, NewTab, ProfilePatch};
use state::ids::IdGen;
use state::model::{Orientation, TabPin};
use state::settings::SettingsPatch;
use state::windows::WindowKind;
use state::{BrowserState, GroupId, ProfileId, TabId, WindowId};

use crate::common::fresh_store;

struct Lcg(u64);

impl Lcg {
    fn next_u64(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    fn usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }
}

fn section_rank(state: &BrowserState, tab: &TabId) -> u8 {
    let entry = state.tab(tab.as_str()).expect("tab exists");
    if entry.pin.as_ref().is_some_and(TabPin::is_tile) {
        0
    } else if state.in_pinned_container(tab.as_str()) {
        1
    } else {
        2
    }
}

fn assert_state_invariants(state: &BrowserState, context: &str) {
    let mut seen_tabs: HashMap<TabId, WindowId> = HashMap::new();
    let mut window_ids: HashSet<WindowId> = HashSet::new();

    for wid in state.window_order.iter() {
        assert!(
            window_ids.insert(wid.clone()),
            "{context}: duplicate window in window_order: {wid}"
        );
        assert!(
            state.windows.contains_key(wid),
            "{context}: window_order references missing window {wid}"
        );
    }
    assert_eq!(
        state.window_order.len(),
        state.windows.len(),
        "{context}: window_order and windows map length mismatch"
    );

    for (wid, window) in state.windows.iter() {
        assert_eq!(&window.id, wid, "{context}: window id key mismatch");
        assert!(
            state.profiles.contains_key(&window.profile_id) || window.profile_id.is_incognito(),
            "{context}: window {wid} references unknown profile {}",
            window.profile_id
        );
        let mut local_seen: HashSet<TabId> = HashSet::new();
        let mut rank_by_profile: HashMap<ProfileId, u8> = HashMap::new();
        for tid in &window.tab_ids {
            assert!(
                local_seen.insert(tid.clone()),
                "{context}: duplicate tab {tid} inside window {wid}"
            );
            assert!(
                seen_tabs.insert(tid.clone(), wid.clone()).is_none(),
                "{context}: tab {tid} present in multiple windows"
            );
            let tab = state
                .tab(tid.as_str())
                .unwrap_or_else(|| panic!("{context}: window {wid} references missing tab {tid}"));
            assert_eq!(
                &tab.window_id, wid,
                "{context}: tab {tid} window_id {} != containing window {wid}",
                tab.window_id
            );
            let rank = section_rank(state, tid);
            let prev = rank_by_profile.entry(tab.profile_id.clone()).or_insert(0);
            assert!(
                rank >= *prev,
                "{context}: section ordering violated in window {wid} profile {}: rank {rank} after {prev} at tab {tid}",
                tab.profile_id
            );
            *prev = rank;
        }
        for (profile, active) in &window.active_tab_ids {
            let tab = state.tab(active.as_str()).unwrap_or_else(|| {
                panic!(
                    "{context}: active_tab_ids[{profile}] in {wid} references missing tab {active}"
                )
            });
            assert_eq!(
                &tab.window_id, wid,
                "{context}: active tab {active} does not belong to window {wid}"
            );
            assert_eq!(
                &tab.profile_id, profile,
                "{context}: active_tab_ids[{profile}] in {wid} points to tab {active} in profile {}",
                tab.profile_id
            );
            assert!(
                local_seen.contains(active),
                "{context}: active tab {active} not listed in window {wid}.tab_ids"
            );
        }
    }

    assert_eq!(
        seen_tabs.len(),
        state.tabs.len(),
        "{context}: bijection broken between state.tabs ({}) and window.tab_ids union ({})",
        state.tabs.len(),
        seen_tabs.len()
    );

    for (tid, tab) in state.tabs.iter() {
        assert_eq!(&tab.id, tid, "{context}: tab id key mismatch");
        assert_eq!(
            seen_tabs.get(tid),
            Some(&tab.window_id),
            "{context}: tab {tid} not listed in its own window {}",
            tab.window_id
        );
        if let Some(group) = state.group_of(tid.as_str()) {
            assert_eq!(
                group.window_id, tab.window_id,
                "{context}: tab {tid} and group {} disagree on window",
                group.id
            );
            assert_eq!(
                group.profile_id, tab.profile_id,
                "{context}: tab {tid} and group {} disagree on profile",
                group.id
            );
            assert!(
                group.tab_ids.contains(tid),
                "{context}: tab {tid} points to group {} which does not list it",
                group.id
            );
        }
        if let Some(split) = state.split_of(tid.as_str()) {
            assert!(
                split.pane_boxes().iter().any(|(pane, _)| pane == tid),
                "{context}: tab {tid} points to split {} which does not contain it",
                split.id
            );
        }
    }

    for (gid, group) in state.groups.iter() {
        assert_eq!(&group.id, gid, "{context}: group id key mismatch");
        assert!(
            state.windows.contains_key(&group.window_id),
            "{context}: group {gid} references missing window {}",
            group.window_id
        );
        let mut group_seen = HashSet::new();
        for tid in &group.tab_ids {
            assert!(
                group_seen.insert(tid.clone()),
                "{context}: duplicate tab {tid} inside group {gid}"
            );
            let tab = state
                .tab(tid.as_str())
                .unwrap_or_else(|| panic!("{context}: group {gid} references missing tab {tid}"));
            assert_eq!(
                tab.window_id, group.window_id,
                "{context}: group {gid} tab {tid} window mismatch"
            );
            let innermost = state.group_of(tid.as_str()).unwrap_or_else(|| {
                panic!("{context}: group {gid} lists tab {tid} with no innermost group")
            });
            let mut is_ancestor_or_self = false;
            let mut walk = Some(innermost.id.clone());
            let mut walk_hops = 0usize;
            while let Some(cur) = walk {
                if &cur == gid {
                    is_ancestor_or_self = true;
                    break;
                }
                walk_hops += 1;
                if walk_hops > state.groups.len() + 1 {
                    break;
                }
                walk = state.groups.get(&cur).and_then(|g| g.parent_id.clone());
            }
            assert!(
                is_ancestor_or_self,
                "{context}: group {gid} lists tab {tid} whose innermost group {} is not {gid} or a descendant",
                innermost.id
            );
        }
        if let Some(parent_id) = &group.parent_id {
            let parent = state.groups.get(parent_id).unwrap_or_else(|| {
                panic!("{context}: group {gid} references missing parent {parent_id}")
            });
            for tid in &group.tab_ids {
                assert!(
                    parent.tab_ids.contains(tid),
                    "{context}: parent group {parent_id} omits tab {tid} listed in child group {gid}"
                );
            }
        }
        let mut cursor = group.parent_id.clone();
        let mut hops = 0usize;
        while let Some(parent_id) = cursor {
            hops += 1;
            assert!(
                hops <= state.groups.len() + 1,
                "{context}: cycle detected in group parent chain from {gid}"
            );
            assert_ne!(
                &parent_id, gid,
                "{context}: group {gid} is its own ancestor"
            );
            let parent = state.groups.get(&parent_id).unwrap_or_else(|| {
                panic!("{context}: group {gid} references missing parent {parent_id}")
            });
            assert_eq!(
                parent.window_id, group.window_id,
                "{context}: nested group {gid} parent {parent_id} in different window"
            );
            cursor = parent.parent_id.clone();
        }
    }

    for (sid, split) in state.splits.iter() {
        assert_eq!(&split.id, sid, "{context}: split id key mismatch");
        let panes: Vec<TabId> = split.pane_boxes().into_iter().map(|(id, _)| id).collect();
        assert!(
            panes.len() >= 2,
            "{context}: split {sid} has fewer than 2 panes ({})",
            panes.len()
        );
        let mut pane_seen = HashSet::new();
        let mut split_profile: Option<ProfileId> = None;
        for tid in &panes {
            assert!(
                pane_seen.insert(tid.clone()),
                "{context}: split {sid} contains duplicate pane {tid}"
            );
            let tab = state
                .tab(tid.as_str())
                .unwrap_or_else(|| panic!("{context}: split {sid} references missing tab {tid}"));
            assert_eq!(
                tab.window_id, split.window_id,
                "{context}: split {sid} pane {tid} belongs to window {} instead of {}",
                tab.window_id, split.window_id
            );
            let expected_profile = split_profile.get_or_insert_with(|| tab.profile_id.clone());
            assert_eq!(
                &tab.profile_id, expected_profile,
                "{context}: split {sid} pane {tid} belongs to profile {} instead of {expected_profile}",
                tab.profile_id
            );
            assert_eq!(
                state.split_of(tid.as_str()).map(|s| &s.id),
                Some(sid),
                "{context}: split {sid} pane {tid} disagrees on split_of"
            );
        }
    }
}

fn fresh_state() -> (BrowserState, IdGen) {
    let mut state = crate::common::fresh_state();
    let ids = IdGen::with_launch("invariants");
    let _ = state
        .apply(
            Action::UpdateSettings {
                patch: SettingsPatch::new().set("warnBeforeMovingTabsToProfile", false),
                from_sync: false,
            },
            1_795_000_000_001,
            &ids,
        )
        .unwrap();
    (state, ids)
}

#[test]
fn state_machine_conserves_tabs_pins_folders_and_splits_across_seeded_transitions() {
    let (mut state, ids) = fresh_state();
    let mut rng = Lcg(0x000A_11CE_5EED_CAFE_u64);
    let mut now = 1_795_000_001_000_i64;

    let default_profile = state.profile_order[0].clone();
    let work_profile = state
        .apply(
            Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            },
            now,
            &ids,
        )
        .unwrap()
        .profile
        .unwrap();
    now += 10;
    let personal_profile = state
        .apply(
            Action::CreateProfile {
                name: "Personal".into(),
                color: None,
                icon: None,
            },
            now,
            &ids,
        )
        .unwrap()
        .profile
        .unwrap();
    now += 10;
    let _ = state.apply(
        Action::ShareProfileData {
            profile: work_profile.clone(),
            with: default_profile.clone(),
        },
        now,
        &ids,
    );
    for profile in [&default_profile, &work_profile] {
        now += 10;
        let _ = state.apply(
            Action::UpdateProfile {
                profile: profile.clone(),
                patch: ProfilePatch {
                    share_top_apps: Some(true),
                    ..Default::default()
                },
            },
            now,
            &ids,
        );
    }

    let w1 = state
        .apply(
            Action::OpenWindow {
                kind: WindowKind::Main,
                profile: Some(default_profile.clone()),
                url: Some("https://start-1.example/".into()),
                frame: None,
            },
            now,
            &ids,
        )
        .unwrap()
        .window
        .unwrap();
    now += 10;
    let w2 = state
        .apply(
            Action::OpenWindow {
                kind: WindowKind::Main,
                profile: Some(default_profile.clone()),
                url: Some("https://start-2.example/".into()),
                frame: None,
            },
            now,
            &ids,
        )
        .unwrap()
        .window
        .unwrap();
    let profiles = [default_profile.clone(), work_profile, personal_profile];

    assert_state_invariants(&state, "initial");

    let mut applied = 0usize;
    for step in 0..320usize {
        now += 50;
        let windows: Vec<WindowId> = state.window_order.to_vec();
        if windows.is_empty() {
            let _ = state.apply(
                Action::OpenWindow {
                    kind: WindowKind::Main,
                    profile: Some(default_profile.clone()),
                    url: Some(format!("https://reopened-{step}.example/")),
                    frame: None,
                },
                now,
                &ids,
            );
            assert_state_invariants(&state, &format!("step {step} reopen-window"));
            continue;
        }
        let target_w = windows[rng.usize(windows.len())].clone();
        let tab_ids: Vec<TabId> = state
            .window(target_w.as_str())
            .map(|w| w.tab_ids.clone())
            .unwrap_or_default();
        let all_tabs: Vec<TabId> = state.tabs.keys().cloned().collect();
        let groups: Vec<GroupId> = state.groups.keys().cloned().collect();

        let op = rng.usize(19);
        let action = match op {
            0..=2 => Action::NewTab {
                window: target_w,
                tab: NewTab {
                    url: Some(format!("https://site-{step}.example/page")),
                    ..NewTab::default()
                },
            },
            3 => {
                if let Some(tab) = tab_ids.get(rng.usize(tab_ids.len())).cloned() {
                    let pin = match rng.usize(3) {
                        0 => Some(TabPin::TILE),
                        1 => Some(TabPin::Row),
                        _ => None,
                    };
                    Action::SetPin { tab, pin }
                } else {
                    continue;
                }
            }
            4 => {
                if tab_ids.len() >= 2 {
                    let tab = tab_ids[rng.usize(tab_ids.len())].clone();
                    let dest_w = windows[rng.usize(windows.len())].clone();
                    let max_idx = state.window(dest_w.as_str()).map_or(0, |w| w.tab_ids.len());
                    Action::MoveTab {
                        tab,
                        window: dest_w,
                        index: rng.usize(max_idx + 1),
                    }
                } else {
                    continue;
                }
            }
            5 => {
                let profile = state.window(target_w.as_str()).unwrap().profile_id.clone();
                let candidates: Vec<TabId> = tab_ids
                    .iter()
                    .filter(|t| {
                        state.tab(t.as_str()).is_some_and(|tab| {
                            tab.profile_id == profile
                                && state.group_of(t.as_str()).is_none()
                                && state.split_of(t.as_str()).is_none()
                                && tab.pin.is_none()
                        })
                    })
                    .take(2)
                    .cloned()
                    .collect();
                if candidates.len() >= 2 {
                    Action::GroupTabs {
                        tabs: candidates,
                        name: format!("Folder {step}"),
                        pinned: rng.usize(2) == 0,
                    }
                } else {
                    continue;
                }
            }
            6 => {
                if let Some(gid) = groups.get(rng.usize(groups.len())).cloned() {
                    let collapsed = state.groups.get(&gid).is_some_and(|g| !g.collapsed);
                    Action::UpdateGroup {
                        group: gid,
                        patch: GroupPatch {
                            collapsed: Some(collapsed),
                            ..Default::default()
                        },
                    }
                } else {
                    continue;
                }
            }
            7 => {
                if let Some(gid) = groups.get(rng.usize(groups.len())).cloned() {
                    Action::Ungroup { group: gid }
                } else {
                    continue;
                }
            }
            8 => {
                let profile = profiles[rng.usize(profiles.len())].clone();
                Action::SwitchProfile {
                    window: target_w,
                    profile,
                }
            }
            9 => {
                if let Some(tab) = all_tabs.get(rng.usize(all_tabs.len())).cloned() {
                    let profile = profiles[rng.usize(profiles.len())].clone();
                    Action::MoveTabsToProfile {
                        tabs: vec![tab],
                        profile,
                        before: None,
                        background: false,
                    }
                } else {
                    continue;
                }
            }
            10 => Action::ClearUnpinned { window: target_w },
            11 => {
                if let Some(tab) = tab_ids.get(rng.usize(tab_ids.len())).cloned() {
                    Action::CloseTabs {
                        tabs: vec![tab],
                        last_closes_window: false,
                    }
                } else {
                    continue;
                }
            }
            12 => Action::ReopenClosed {
                window: Some(target_w),
            },
            13 => {
                let profile = state.window(target_w.as_str()).unwrap().profile_id.clone();
                let candidates: Vec<TabId> = tab_ids
                    .iter()
                    .filter(|t| {
                        state.tab(t.as_str()).is_some_and(|tab| {
                            tab.profile_id == profile
                                && state.split_of(t.as_str()).is_none()
                                && !tab.pin.as_ref().is_some_and(TabPin::is_tile)
                        })
                    })
                    .take(2)
                    .cloned()
                    .collect();
                if candidates.len() == 2 {
                    Action::SplitTabs {
                        tabs: candidates,
                        orientation: Orientation::Horizontal,
                    }
                } else {
                    continue;
                }
            }
            14 => {
                if let Some(tab) = tab_ids
                    .iter()
                    .find(|t| state.split_of(t.as_str()).is_some())
                    .cloned()
                {
                    Action::RemoveFromSplit { tab }
                } else {
                    continue;
                }
            }
            15 => {
                let tiles: Vec<TabId> = tab_ids
                    .iter()
                    .filter(|t| {
                        state
                            .tab(t.as_str())
                            .is_some_and(|tab| tab.pin.as_ref().is_some_and(TabPin::is_tile))
                    })
                    .cloned()
                    .collect();
                if tiles.len() >= 2 {
                    Action::AddToTileFolder {
                        tabs: vec![tiles[0].clone()],
                        onto: tiles[1].clone(),
                        before: None,
                    }
                } else {
                    continue;
                }
            }
            16 => {
                if let Some(tab) = tab_ids.get(rng.usize(tab_ids.len())).cloned() {
                    Action::ActivateTab { tab }
                } else {
                    continue;
                }
            }
            17 => {
                if let Some(parent) = groups
                    .iter()
                    .find(|g| state.groups.get(*g).is_some_and(|g| g.parent_id.is_none()))
                    .cloned()
                {
                    Action::NewNestedGroup { parent }
                } else {
                    continue;
                }
            }
            _ => {
                if let Some(tab) = tab_ids.get(rng.usize(tab_ids.len())).cloned() {
                    Action::DuplicateTab {
                        tab,
                        background: false,
                    }
                } else {
                    continue;
                }
            }
        };

        let preserve_tabs_on_activate = match &action {
            Action::ActivateTab { tab } => state
                .tab(tab.as_str())
                .is_some_and(|t| !t.pin.as_ref().is_some_and(TabPin::is_tile)),
            _ => false,
        };
        let tabs_before: Option<HashSet<TabId>> =
            preserve_tabs_on_activate.then(|| state.tabs.keys().cloned().collect());

        if state.apply(action, now, &ids).is_ok() {
            applied += 1;
            if let Some(before) = tabs_before {
                let after: HashSet<TabId> = state.tabs.keys().cloned().collect();
                assert_eq!(
                    after, before,
                    "step {step} op {op}: ordinary ActivateTab must conserve all tab IDs"
                );
            }
        }
        assert_state_invariants(&state, &format!("step {step} op {op}"));

        if step % 25 == 0 {
            let empty_recorded = HashMap::new();
            for profile in &profiles {
                let extracted = pinned_values(&state, profile, &|_| None, &empty_recorded, now);
                for (key, value) in &extracted {
                    assert!(
                        !value.is_null(),
                        "step {step}: pinned_values({profile}) emitted null for key {key}"
                    );
                }
                let expected_pin_keys: HashSet<String> = state
                    .tabs
                    .values()
                    .filter(|t| {
                        t.profile_id == *profile
                            && (t.pin.is_some() || state.in_pinned_container(t.id.as_str()))
                    })
                    .map(|t| t.pin_key().to_owned())
                    .collect();
                for pin_key in &expected_pin_keys {
                    let record_key = format!("{PIN_TAB}{pin_key}");
                    assert!(
                        extracted.contains_key(&record_key),
                        "step {step}: pinned_values({profile}) omitted record {record_key}"
                    );
                }
                for window in state.windows.values() {
                    let blocks = pinned_blocks(&state.tabs, &state.groups, window, profile);
                    let mut block_tabs = HashSet::new();
                    for block in &blocks {
                        for tid in &block.ids {
                            assert!(
                                block_tabs.insert(tid.clone()),
                                "step {step}: pinned_blocks duplicated tab {tid} in window {}",
                                window.id
                            );
                        }
                    }
                    let expected_tabs: HashSet<TabId> = window
                        .tab_ids
                        .iter()
                        .filter(|tid| {
                            state.tab(tid.as_str()).is_some_and(|t| {
                                t.profile_id == *profile
                                    && !t.pin.as_ref().is_some_and(TabPin::is_tile)
                                    && state.in_pinned_container(tid.as_str())
                            })
                        })
                        .cloned()
                        .collect();
                    assert_eq!(
                        block_tabs, expected_tabs,
                        "step {step}: pinned_blocks mismatch for ({}, {profile})",
                        window.id
                    );
                }
            }
        }
    }

    assert!(
        applied >= 150,
        "seeded state machine must apply a substantial transition sequence (applied={applied})"
    );

    assert!(state.window(w1.as_str()).is_some() || state.window(w2.as_str()).is_some());
    assert_state_invariants(&state, "final");
}

struct CoordinatorHarness {
    app: Arc<AppCoordinator>,
    engine: Arc<MockBrowserEngine>,
}

impl CoordinatorHarness {
    fn new() -> Self {
        let store = Arc::new(fresh_store("multi-space"));
        let engine = Arc::new(MockBrowserEngine::started());
        let shared: Arc<dyn BrowserEngine> = engine.clone();
        let app = AppCoordinator::new(store, shared, CoordinatorConfig::default());
        app.set_waker(|| {});
        app.start();
        let h = Self { app, engine };
        h.pump();
        h
    }

    fn pump(&self) {
        for _ in 0..16 {
            self.app.poll_parked();
            if self.app.pump().rounds == 0 && self.app.poll_parked() == 0 {
                break;
            }
        }
    }

    fn state(&self) -> Arc<BrowserState> {
        self.app.store().snapshot()
    }

    fn main_window(&self) -> WindowId {
        let state = self.state();
        state
            .window_order
            .iter()
            .find(|id| {
                state
                    .window(id.as_str())
                    .is_some_and(|w| w.kind == WindowKind::Main)
            })
            .cloned()
            .expect("main window")
    }

    fn open(&self, window: &WindowId, url: &str) -> TabId {
        let tab = self
            .app
            .dispatch_action(Action::NewTab {
                window: window.clone(),
                tab: NewTab {
                    url: Some(url.into()),
                    ..NewTab::default()
                },
            })
            .unwrap()
            .tab
            .unwrap();
        self.pump();
        tab
    }
}

#[test]
fn multi_window_and_shared_data_spaces_preserve_top_apps_and_pins_without_loss() {
    let h = CoordinatorHarness::new();
    let w1 = h.main_window();
    let default = h.state().window(w1.as_str()).unwrap().profile_id.clone();

    let work = h
        .app
        .dispatch_action(Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        })
        .unwrap()
        .profile
        .unwrap();
    let isolated = h
        .app
        .dispatch_action(Action::CreateProfile {
            name: "Isolated".into(),
            color: None,
            icon: None,
        })
        .unwrap()
        .profile
        .unwrap();
    h.app
        .dispatch_action(Action::ShareProfileData {
            profile: work.clone(),
            with: default.clone(),
        })
        .unwrap();
    for profile in [&default, &work] {
        h.app
            .dispatch_action(Action::UpdateProfile {
                profile: profile.clone(),
                patch: ProfilePatch {
                    share_top_apps: Some(true),
                    ..Default::default()
                },
            })
            .unwrap();
    }
    h.pump();

    let top_app = h.open(&w1, "https://music.example/stream");
    h.app
        .dispatch_action(Action::PinTabs {
            tabs: vec![top_app.clone()],
            pin: Some(TabPin::TILE),
        })
        .unwrap();
    let pinned_row = h.open(&w1, "https://docs.example/pinned");
    h.app
        .dispatch_action(Action::PinTabs {
            tabs: vec![pinned_row],
            pin: Some(TabPin::Row),
        })
        .unwrap();
    h.pump();
    assert_state_invariants(&h.state(), "after pinning in w1");

    let live_top_app_engine = h
        .app
        .engine_tab(&top_app)
        .expect("top app has an engine tab");

    let w2 = h
        .app
        .dispatch_action(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: Some(default.clone()),
            url: Some("https://secondary.example/".into()),
            frame: None,
        })
        .unwrap()
        .window
        .unwrap();
    h.pump();
    assert_state_invariants(&h.state(), "after opening w2");

    let w2_has_pinned_row = h
        .state()
        .window(w2.as_str())
        .unwrap()
        .tab_ids
        .iter()
        .any(|t| {
            h.state().tab(t.as_str()).is_some_and(|tab| {
                tab.url == "https://docs.example/pinned"
                    && tab.profile_id == default
                    && tab.pin == Some(TabPin::Row)
            })
        });
    assert!(
        w2_has_pinned_row,
        "secondary window mirrors pinned rows of the same space"
    );

    h.app
        .dispatch_action(Action::SwitchProfile {
            window: w1.clone(),
            profile: work.clone(),
        })
        .unwrap();
    let work_mirror = h
        .state()
        .window(w1.as_str())
        .unwrap()
        .tab_ids
        .iter()
        .find(|t| {
            h.state().tab(t.as_str()).is_some_and(|tab| {
                tab.profile_id == work && tab.pin.as_ref().is_some_and(TabPin::is_tile)
            })
        })
        .cloned()
        .expect("shared top app mirrored into shared-data work space");
    let activation_events = h.engine.subscribe();
    h.app
        .dispatch_action(Action::ActivateTab { tab: work_mirror })
        .unwrap();
    h.pump();
    assert_state_invariants(&h.state(), "after activating top app in shared work space");
    let after_work_activate = h.state();
    assert_eq!(
        after_work_activate
            .window(w1.as_str())
            .map(|w| &w.profile_id),
        Some(&work),
        "w1 must display Work after switching to Work and activating the shared top app mirror"
    );
    assert_eq!(
        after_work_activate
            .window(w1.as_str())
            .and_then(|w| w.active_tab_ids.get(&work)),
        Some(&top_app),
        "activating shared top app mirror in Work must hand off and select the live top app tab in Work"
    );
    assert_eq!(
        after_work_activate
            .tab(top_app.as_str())
            .map(|t| &t.profile_id),
        Some(&work),
        "live top app tab must move into Work profile after shared-data handoff"
    );
    assert_eq!(
        h.app.engine_tab(&top_app),
        Some(live_top_app_engine),
        "shared top app keeps its live engine page across shared-data spaces"
    );
    let inserted_during_activation: Vec<_> = activation_events
        .drain()
        .into_iter()
        .filter(|event| matches!(event, engine::EngineEvent::TabInserted { .. }))
        .collect();
    assert!(
        inserted_during_activation.is_empty(),
        "activating shared top app mirror in shared-data space must not open any engine page during activation: {inserted_during_activation:?}"
    );
    let live_music_pages: Vec<_> = h
        .state()
        .tabs
        .values()
        .filter(|tab| tab.url == "https://music.example/stream")
        .filter_map(|tab| h.app.engine_tab(&tab.id))
        .collect();
    assert_eq!(
        live_music_pages,
        vec![live_top_app_engine],
        "activating shared top app mirror in shared-data space must not open a second engine page"
    );
    assert_eq!(
        h.state().window(w2.as_str()).unwrap().profile_id,
        default,
        "switching space in w1 leaves w2 on its own space"
    );

    h.app
        .dispatch_action(Action::SwitchProfile {
            window: w1.clone(),
            profile: isolated.clone(),
        })
        .unwrap();
    h.pump();
    let after_isolated_switch = h.state();
    assert_state_invariants(
        &after_isolated_switch,
        "after switching w1 to isolated space",
    );
    assert_eq!(
        after_isolated_switch
            .window(w1.as_str())
            .map(|w| &w.profile_id),
        Some(&isolated),
        "w1 must switch to the isolated profile before checking its tiles"
    );
    let has_isolated_tiles = after_isolated_switch
        .window(w1.as_str())
        .unwrap()
        .tab_ids
        .iter()
        .any(|t| {
            after_isolated_switch.tab(t.as_str()).is_some_and(|tab| {
                tab.profile_id == isolated && tab.pin.as_ref().is_some_and(TabPin::is_tile)
            })
        });
    assert!(
        !has_isolated_tiles,
        "isolated space does not receive shared-data top apps"
    );

    h.app
        .dispatch_action(Action::CloseWindow { window: w1.clone() })
        .unwrap();
    h.pump();
    assert_state_invariants(&h.state(), "after closing w1");
    assert!(
        h.state().window(w1.as_str()).is_none(),
        "w1 must be absent from state after CloseWindow"
    );
    assert!(
        h.state().window(w2.as_str()).is_some(),
        "w2 remains open after w1 closes"
    );
    let w2_still_has_pin = h
        .state()
        .window(w2.as_str())
        .unwrap()
        .tab_ids
        .iter()
        .any(|t| {
            h.state().tab(t.as_str()).is_some_and(|tab| {
                tab.url == "https://docs.example/pinned"
                    && tab.profile_id == default
                    && tab.pin == Some(TabPin::Row)
            })
        });
    assert!(
        w2_still_has_pin,
        "closing w1 preserves mirrored pinned rows in w2"
    );
    let w2_still_has_top_app = h
        .state()
        .window(w2.as_str())
        .unwrap()
        .tab_ids
        .iter()
        .any(|t| {
            h.state().tab(t.as_str()).is_some_and(|tab| {
                tab.url == "https://music.example/stream"
                    && tab.profile_id == default
                    && tab.pin.as_ref().is_some_and(TabPin::is_tile)
            })
        });
    assert!(
        w2_still_has_top_app,
        "closing w1 preserves shared top app in w2"
    );
    let _ = h.engine.calls();
}
