use std::collections::{BTreeMap, BTreeSet};

use crate::chaos_support::{Fixture, NOW, Seed, session_round_trip};
use engine::{BrowserEngine, EngineEvent, EngineTabId, PipState};
use state::actions::{Action, NewTab};
use state::model::{PageEngine, TabPin};
use state::settings::SettingsPatch;
use state::{BrowserState, ProfileId, TabId, WindowId};
use ui::UiHost;
use ui::sidebar::tab_switcher::{in_order_tab_ids, recent_tab_ids, session_tab_ids};

type SavedPins = BTreeMap<ProfileId, BTreeSet<(String, String, String)>>;

fn saved_pins(state: &BrowserState) -> SavedPins {
    let mut saved: SavedPins = state
        .profile_order
        .iter()
        .map(|id| (id.clone(), BTreeSet::new()))
        .collect();
    for tab in state.tabs.values() {
        if let Some(pin) = &tab.pin {
            saved.get_mut(&tab.profile_id).unwrap().insert((
                if pin.is_tile() { "tile" } else { "row" }.into(),
                tab.id.to_string(),
                tab.pinned_url.as_ref().unwrap_or(&tab.url).clone(),
            ));
        }
    }
    for group in state.groups.values().filter(|group| group.pinned) {
        saved.get_mut(&group.profile_id).unwrap().insert((
            "folder".into(),
            group.id.to_string(),
            group.name.clone(),
        ));
        for id in &group.tab_ids {
            saved.get_mut(&group.profile_id).unwrap().insert((
                group.id.to_string(),
                id.to_string(),
                state.tabs[id].url.clone(),
            ));
        }
    }
    for (profile, park) in &state.persisted.parked_pins {
        for tab in &park.tabs {
            saved.get_mut(profile).unwrap().insert((
                tab.group_id.clone().unwrap_or_else(|| {
                    if tab.snapshot.pin.as_ref().is_some_and(TabPin::is_tile) {
                        "tile".into()
                    } else {
                        "row".into()
                    }
                }),
                tab.id.clone(),
                tab.snapshot
                    .pinned_url
                    .as_ref()
                    .unwrap_or(&tab.snapshot.url)
                    .clone(),
            ));
        }
        for group in &park.groups {
            saved.get_mut(profile).unwrap().insert((
                "folder".into(),
                group.id.clone(),
                group.name.clone(),
            ));
        }
    }
    saved
}

fn asleep_pins(fixture: &Fixture, state: &BrowserState) -> BTreeMap<TabId, Option<EngineTabId>> {
    state
        .tabs
        .values()
        .filter(|tab| {
            tab.page.is_asleep()
                && (state.in_pinned_container(tab.id.as_str())
                    || state
                        .bookmarks_of(&tab.profile_id)
                        .is_some_and(|tree| tree.find_url(&tab.url).is_some()))
        })
        .map(|tab| (tab.id.clone(), fixture.app.engine_tab(&tab.id)))
        .collect()
}

fn report_playing(fixture: &Fixture, engine: EngineTabId, pip: bool) {
    fixture.engine.simulate_audio(engine, true).unwrap();
    fixture
        .engine
        .simulate_page_message(
            engine,
            "nowPlaying",
            r#"{"title":"Fixture video","playbackState":"playing","controllable":true,"hasVideo":true}"#,
            "",
            true,
        )
        .unwrap();
    if pip {
        fixture.engine.emit(EngineEvent::PipChanged {
            tab: engine,
            state: PipState {
                active: true,
                ..PipState::default()
            },
        });
    }
    fixture.settle();
}

fn check_switcher(fixture: &Fixture, witness: Option<&TabId>, context: &str) {
    let state = fixture.state();
    for window in state.windows.values() {
        let expected = witness
            .filter(|id| state.tabs[*id].window_id == window.id)
            .or_else(|| {
                state
                    .active_tab(window.id.as_str())
                    .filter(|tab| {
                        tab.page.has_page() && !tab.live.discarded && !state.hidden_empty_card(tab)
                    })
                    .map(|tab| &tab.id)
            });
        for candidates in [
            recent_tab_ids(&state, window.id.as_str(), NOW),
            session_tab_ids(&state, window.id.as_str(), NOW - 1, NOW),
            in_order_tab_ids(&state, window.id.as_str()),
        ] {
            if let Some(expected) = expected {
                assert!(
                    candidates.contains(expected),
                    "{context}: eligible switcher tab {expected} is missing"
                );
            }
            let mut unique = BTreeSet::new();
            for id in candidates {
                assert!(
                    unique.insert(id.clone()),
                    "{context}: duplicate switcher candidate {id}"
                );
                let tab = state
                    .tabs
                    .get(&id)
                    .unwrap_or_else(|| panic!("{context}: dead switcher candidate {id}"));
                assert_eq!(
                    tab.profile_id, window.profile_id,
                    "{context}: hidden space in switcher"
                );
                assert!(
                    !tab.live.peek
                        && !state.hidden_empty_card(tab)
                        && !tab.page.is_asleep()
                        && !tab.live.discarded,
                    "{context}: hidden or unloaded switcher candidate {id}",
                );
            }
        }
    }
}

fn check_media(fixture: &Fixture, seen: &BTreeSet<TabId>, context: &str) {
    let state = fixture.state();
    for id in seen {
        let tab = state.tabs.get(id);
        if tab.is_none_or(|tab| tab.page.is_asleep() || tab.live.discarded) {
            assert!(
                !tab.is_some_and(|tab| tab.live.audible),
                "{context}: audible retired tab {id}"
            );
            assert!(
                fixture.app.media_session(id).is_none(),
                "{context}: retired tab {id} kept a media card"
            );
            assert!(
                !fixture.app.media_pip_open(id),
                "{context}: retired tab {id} kept PiP"
            );
        }
    }
}

fn assert_close_did_not_wake(
    fixture: &Fixture,
    asleep: &BTreeMap<TabId, Option<EngineTabId>>,
    context: &str,
) {
    let state = fixture.state();
    for (id, before) in asleep {
        let page = state.tabs.get(id).map(|tab| &tab.page);
        let after = fixture.app.engine_tab(id);
        assert!(
            page.is_none_or(|page| page.is_asleep()) && (after.is_none() || after == *before),
            "{context}: Close Tab woke sleeping pin or bookmark {id}: page {page:?}, engine {before:?} -> {after:?}",
        );
    }
}

fn drain_with_close_tab(fixture: &Fixture, window: &WindowId, context: &str) {
    let state = fixture.state();
    let profile = state.windows[window].profile_id.clone();
    let live = state
        .view_tabs(window.as_str(), Some(&profile))
        .iter()
        .filter(|tab| !tab.page.is_asleep())
        .count();
    let asleep = asleep_pins(fixture, &state);
    drop(state);
    let mut trace = Vec::new();
    for _ in 0..=live {
        let snapshot = fixture.state();
        let Some(shown) = snapshot.windows.get(window) else {
            return;
        };
        let active = snapshot
            .active_tab(window.as_str())
            .map(|tab| (tab.id.clone(), tab.page.kind.clone(), tab.pin.clone()));
        let command = fixture.app.run_command("closeTab", None).unwrap();
        trace.push((active, shown.chrome.command_bar.open, command));
        fixture.settle();
        assert_close_did_not_wake(fixture, &asleep, context);
    }
    let snapshot = fixture.state();
    let remaining: Vec<_> = snapshot
        .view_tabs(window.as_str(), Some(&profile))
        .into_iter()
        .filter(|tab| !tab.url.is_empty() && !tab.page.is_asleep())
        .map(|tab| (&tab.id, &tab.page.kind, &tab.pin))
        .collect();
    assert!(
        remaining.is_empty(),
        "{context}: Close Tab failed to drain {live} live tabs in {} commands: {trace:?}, remaining {remaining:?}",
        live + 1,
    );
}

fn check_after_step(fixture: &Fixture, seen: &BTreeSet<TabId>, context: &str) {
    check_switcher(fixture, None, context);
    check_media(fixture, seen, context);
}

#[test]
fn seeded_lifecycle_keeps_close_media_switcher_and_session_invariants() {
    const SEED: u64 = 0x91a5_342f_ec7d_0001;
    let mut random = Seed::new(SEED);
    let mut fixture = Fixture::new("life-start");
    fixture.act(Action::UpdateSettings {
        patch: SettingsPatch::new()
            .set("warnBeforeClosingWindow", false)
            .set("warnBeforeClosingLastTab", false)
            .set("warnBeforeClosingTabGroup", false),
        from_sync: false,
    });
    let profiles = [
        ProfileId::default_profile(),
        fixture.profile(1),
        fixture.profile(2),
    ];
    let mut window = fixture.app.focused_window().unwrap();
    for (index, profile) in profiles.iter().enumerate() {
        fixture.switch(&window, profile);
        let row = fixture.open(&window, &format!("https://pin.test/{index}"));
        fixture.act(Action::SetPin {
            tab: row,
            pin: Some(TabPin::Row),
        });
        let tile = fixture.open(&window, &format!("https://tile.test/{index}"));
        fixture.act(Action::SetPin {
            tab: tile,
            pin: Some(TabPin::TILE),
        });
        let member = fixture.open(&window, &format!("https://folder.test/{index}"));
        fixture.act(Action::GroupTabs {
            tabs: vec![member],
            name: format!("Saved folder {index}"),
            pinned: true,
        });
        fixture.open(&window, &format!("https://active.test/{index}"));
    }
    let witness = fixture
        .state()
        .active_tab(window.as_str())
        .expect("seeded active tab")
        .id
        .clone();
    check_switcher(&fixture, Some(&witness), "switcher witness");
    let mut seen = BTreeSet::new();
    let mut exercised = [0; 13];
    for step in 0..500 {
        let state = fixture.state();
        seen.extend(state.tabs.keys().cloned());
        let picked = random.index(exercised.len());
        let tabs: Vec<_> = state
            .view_tabs(window.as_str(), None)
            .into_iter()
            .filter(|tab| !tab.url.is_empty())
            .collect();
        let tab = (!tabs.is_empty()).then(|| *random.choose(&tabs));
        let context = format!("seed {SEED:#x} step {step} operation {picked}");
        let action = match (picked, tab) {
            (0, _) => {
                fixture.open(&window, &format!("https://chaos.test/{step}"));
                None
            }
            (1, Some(tab)) => Some(Action::CloseTabs {
                tabs: vec![tab.id.clone()],
                last_closes_window: false,
            }),
            (2, Some(tab)) => Some(Action::SetPin {
                tab: tab.id.clone(),
                pin: Some(TabPin::Row),
            }),
            (3, Some(tab)) => Some(Action::AddBookmark {
                profile: tab.profile_id.clone(),
                parent: None,
                title: format!("Bookmark {step}"),
                url: tab.url.clone(),
            }),
            (4, Some(tab)) => Some(Action::SleepTabs {
                tabs: vec![tab.id.clone()],
            }),
            (5, Some(tab)) => Some(Action::ActivateTab {
                tab: tab.id.clone(),
            }),
            (6, Some(tab)) => Some(Action::MovePage {
                tab: tab.id.clone(),
                engine: if state::engines::tab_engine(&state, tab.id.as_str()) == PageEngine::Webkit
                {
                    PageEngine::Chromium
                } else {
                    PageEngine::Webkit
                },
            }),
            (7 | 8, Some(tab))
                if tab.page.has_page()
                    && !tab.live.discarded
                    && fixture.app.engine_tab(&tab.id).is_some() =>
            {
                let engine = fixture.app.engine_tab(&tab.id).unwrap();
                report_playing(&fixture, engine, picked == 8);
                assert!(
                    fixture.app.media_session(&tab.id).is_some(),
                    "{context}: fixture did not create media"
                );
                if picked == 8 {
                    assert!(
                        fixture.app.media_pip_open(&tab.id),
                        "{context}: fixture did not report PiP"
                    );
                }
                None
            }
            (9, _) => Some(Action::SwitchProfile {
                window: window.clone(),
                profile: random.choose(&profiles).clone(),
            }),
            (10, _) => {
                let before = saved_pins(&state);
                fixture.app.quit_now();
                assert!(
                    fixture.app.is_shutting_down(),
                    "{context}: quit did not start"
                );
                let session = session_round_trip(&fixture.state());
                fixture = Fixture::from_session(session, &format!("life-reopen-{step}"));
                window = fixture.app.focused_window().unwrap();
                assert_eq!(
                    saved_pins(&fixture.state()),
                    before,
                    "{context}: quit/reopen altered pin inventory"
                );
                None
            }
            (11, Some(tab)) => {
                if !fixture
                    .app
                    .engine_tab(&tab.id)
                    .is_some_and(|id| fixture.engine.discard(id).unwrap())
                {
                    check_after_step(&fixture, &seen, &context);
                    continue;
                }
                fixture.settle();
                None
            }
            (12, _) => {
                fixture.act(Action::UpdateSettings {
                    patch: SettingsPatch::new().set(
                        "newTabOpens",
                        if random.index(2) == 0 {
                            "commandBar"
                        } else {
                            "page"
                        },
                    ),
                    from_sync: false,
                });
                Some(Action::NewTab {
                    window: window.clone(),
                    tab: NewTab::default(),
                })
            }
            _ => {
                check_after_step(&fixture, &seen, &context);
                continue;
            }
        };
        exercised[picked] += 1;
        if let Some(action) = action {
            let asleep = (picked == 1).then(|| asleep_pins(&fixture, &state));
            fixture.act(action);
            if let Some(asleep) = asleep {
                assert_close_did_not_wake(&fixture, &asleep, &context);
            }
        }
        check_after_step(&fixture, &seen, &context);
    }
    assert!(exercised.iter().all(|count| *count > 0), "{exercised:?}");
    fixture.act(Action::FocusWindow {
        window: window.clone(),
    });
    drain_with_close_tab(&fixture, &window, "final Cmd+W drain");
}
