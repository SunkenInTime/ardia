use std::collections::BTreeSet;
use std::sync::Arc;

use app::links::Batch;
use state::actions::{Action, GroupPatch, ProfilePatch};
use state::model::{Frame, TabPin};
use state::settings::SettingsPatch;
use state::windows::WindowKind;
use state::{ProfileId, TabId, WindowId};
use ui::sidebar::strip_drag::{self, CrossDrag, Release, ScreenRect};

use crate::chaos_support::{Fixture, Seed};

fn open_window(fixture: &Fixture, x: f64) -> WindowId {
    fixture
        .act(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: Some(Frame {
                x,
                y: 0.0,
                width: 1200.0,
                height: 800.0,
            }),
        })
        .window
        .unwrap()
}

fn share(fixture: &Fixture, profiles: &[ProfileId]) {
    let root = &profiles[0];
    for profile in &profiles[1..] {
        fixture.act(Action::ShareProfileData {
            profile: profile.clone(),
            with: root.clone(),
        });
    }
    for profile in profiles {
        fixture.act(Action::UpdateProfile {
            profile: profile.clone(),
            patch: ProfilePatch {
                share_top_apps: Some(true),
                ..ProfilePatch::default()
            },
        });
    }
}

fn tiles(fixture: &Fixture, window: &WindowId, profile: &ProfileId) -> Vec<(String, TabId)> {
    let state = fixture.state();
    state.windows[window]
        .tab_ids
        .iter()
        .map(|id| &state.tabs[id])
        .filter(|tab| &tab.profile_id == profile && tab.pin.as_ref().is_some_and(TabPin::is_tile))
        .map(|tab| {
            (
                tab.pinned_url.as_ref().unwrap_or(&tab.url).clone(),
                tab.id.clone(),
            )
        })
        .collect()
}

fn check_shared_tiles(
    fixture: &Fixture,
    windows: &[WindowId],
    profiles: &[ProfileId],
    expected: &BTreeSet<String>,
    context: &str,
) {
    for window in windows {
        for profile in profiles {
            let tiles = tiles(fixture, window, profile);
            let actual = tiles
                .iter()
                .map(|(url, _)| url.clone())
                .collect::<BTreeSet<_>>();
            assert_eq!(&actual, expected, "{context}: tiles in {window}/{profile}");
            assert_eq!(
                tiles.len(),
                expected.len(),
                "{context}: duplicate tiles in {window}/{profile}"
            );
        }
    }
}

fn assert_link_profile(fixture: &Fixture, url: &str, profile: &ProfileId, context: &str) {
    let state = fixture.state();
    let opened: Vec<_> = state.tabs.values().filter(|tab| tab.url == url).collect();
    assert_eq!(opened.len(), 1, "{context}: expected one tab for {url}");
    assert_eq!(
        &opened[0].profile_id, profile,
        "{context}: link changed profile"
    );
}

#[test]
fn seeded_shared_top_apps_and_link_isolation() {
    const SEED: u64 = 0x5db3_21ff_3c40_0002;
    let mut random = Seed::new(SEED);
    let fixture = Fixture::new("isolation");
    let profiles = [
        ProfileId::default_profile(),
        fixture.profile(1),
        fixture.profile(2),
        fixture.profile(3),
    ];
    share(&fixture, &profiles);
    fixture.act(Action::UpdateSettings {
        patch: SettingsPatch::new().set("openLinksInLittleArdia", false),
        from_sync: false,
    });
    let windows = [
        fixture.app.focused_window().unwrap(),
        open_window(&fixture, 100.0),
        open_window(&fixture, 200.0),
    ];
    for window in &windows {
        for profile in &profiles {
            fixture.switch(window, profile);
        }
    }
    let mut expected = BTreeSet::new();
    let mut exercised = [0; 8];
    for step in 0..320 {
        let window = random.choose(&windows);
        let profile = random.choose(&profiles);
        let other_window =
            &windows[(windows.iter().position(|id| id == window).unwrap() + 1) % windows.len()];
        let other_profile =
            &profiles[(profiles.iter().position(|id| id == profile).unwrap() + 1) % profiles.len()];
        fixture.switch(window, profile);
        fixture.act(Action::FocusWindow {
            window: window.clone(),
        });
        let picked = random.index(exercised.len());
        let context = format!("seed {SEED:#x} step {step} operation {picked}");
        let url = format!("https://isolation.test/{step}");
        match picked {
            0 | 1 if expected.len() < 6 => {
                let tab = fixture.open(window, &url);
                if picked == 1 {
                    fixture.act(Action::SetPin {
                        tab: tab.clone(),
                        pin: Some(TabPin::Row),
                    });
                    check_shared_tiles(&fixture, &windows, &profiles, &expected, &context);
                }
                fixture.act(Action::SetPin {
                    tab,
                    pin: Some(TabPin::TILE),
                });
                expected.insert(url);
            }
            2 if !expected.is_empty() => {
                let existing = tiles(&fixture, window, profile);
                let (url, tab) = random.choose(&existing);
                fixture.act(Action::SetPin {
                    tab: tab.clone(),
                    pin: None,
                });
                expected.remove(url);
                fixture.switch(other_window, other_profile);
            }
            3 | 4 => {
                let row = fixture.open(window, &url);
                let member = fixture.open(window, &format!("{url}/member"));
                let group = fixture
                    .act(Action::GroupTabs {
                        tabs: vec![member],
                        name: format!("Folder {step}"),
                        pinned: true,
                    })
                    .group
                    .unwrap();
                fixture.act(Action::DropIntoGroup {
                    group: group.clone(),
                    tabs: vec![row.clone()],
                });
                check_shared_tiles(&fixture, &windows, &profiles, &expected, &context);
                fixture.act(Action::UpdateGroup {
                    group: group.clone(),
                    patch: GroupPatch {
                        name: Some(format!("Renamed {step}")),
                        collapsed: Some(true),
                        ..GroupPatch::default()
                    },
                });
                if picked == 3 {
                    fixture.act(Action::SetPin {
                        tab: row,
                        pin: None,
                    });
                } else {
                    fixture.act(Action::Ungroup { group });
                }
            }
            5 => {
                let tab = fixture.open(window, &url);
                fixture.switch(other_window, profile);
                fixture.act(Action::MoveTab {
                    tab: tab.clone(),
                    window: other_window.clone(),
                    index: 0,
                });
                assert_eq!(
                    &fixture.state().tabs[&tab].profile_id,
                    profile,
                    "{context}: drag changed profile"
                );
                assert_eq!(
                    &fixture.state().tabs[&tab].window_id,
                    other_window,
                    "{context}: drag missed destination"
                );
            }
            6 => {
                fixture.app.open_url(&url);
                fixture.settle();
                assert_link_profile(&fixture, &url, profile, &context);
            }
            7 => {
                let batch = Batch {
                    id: step as u64,
                    index: 1,
                    len: 2,
                };
                fixture.app.open_url_at(&url, batch);
                fixture.settle();
                assert!(
                    !fixture.state().tabs.values().any(|tab| tab.url == url),
                    "{context}: batch did not hold the link"
                );
                fixture.switch(window, other_profile);
                fixture.switch(other_window, other_profile);
                fixture.act(Action::FocusWindow {
                    window: other_window.clone(),
                });
                let earlier = format!("{url}/first");
                fixture
                    .app
                    .open_url_at(&earlier, Batch { index: 0, ..batch });
                fixture.settle();
                assert_link_profile(&fixture, &earlier, other_profile, &context);
                assert_link_profile(&fixture, &url, profile, &context);
            }
            _ => {
                check_shared_tiles(&fixture, &windows, &profiles, &expected, &context);
                continue;
            }
        }
        exercised[picked] += 1;
        check_shared_tiles(&fixture, &windows, &profiles, &expected, &context);
    }
    assert!(
        exercised.into_iter().all(|count| count > 0),
        "{exercised:?}"
    );
}

#[test]
fn overlapping_drops_follow_window_focus_and_keep_the_source() {
    let fixture = Fixture::new("overlap");
    let a = fixture.app.focused_window().unwrap();
    let b = open_window(&fixture, 100.0);
    let c = open_window(&fixture, 200.0);
    strip_drag::with(|drag| *drag = CrossDrag::default());
    for (window, x) in [(&a, 0.0), (&b, 100.0), (&c, 200.0)] {
        strip_drag::note_bounds(
            window,
            ScreenRect {
                x,
                y: 0.0,
                w: 250.0,
                h: 250.0,
                scale: 1.0,
            },
        );
    }
    let tab = fixture.open(&a, "https://drag.test/");
    strip_drag::note_window_order(Arc::new(vec![b.clone(), c.clone(), a.clone()]));
    for (front, floating, visible, target) in [
        (&b, false, true, &b),
        (&c, false, true, &c),
        (&c, true, true, &b),
        (&c, true, false, &c),
        (&c, true, true, &b),
        (&c, false, true, &c),
    ] {
        strip_drag::note_window_floating(&b, floating);
        strip_drag::note_window_visibility(&b, visible);
        fixture.act(Action::FocusWindow {
            window: front.clone(),
        });
        strip_drag::moved(&a, &tab, (300.0, 10.0));
        let state = fixture.state();
        assert_eq!(
            strip_drag::incoming(&b, &state.focus_order).is_some(),
            target == &b
        );
        assert_eq!(
            strip_drag::incoming(&c, &state.focus_order).is_some(),
            target == &c
        );
        let Some(Release::Across(landing)) = strip_drag::release(&a, &fixture.state().focus_order)
        else {
            panic!("drop missed both destination windows");
        };
        assert_eq!(
            &landing.window, target,
            "drop targeted an occluded destination"
        );
        strip_drag::moved(&a, &tab, (225.0, 10.0));
        assert!(
            strip_drag::release(&a, &fixture.state().focus_order).is_none(),
            "drop left its source in the overlap"
        );
    }
}

#[test]
fn a_pinned_group_edit_repairs_a_stale_tile_snapshot() {
    let fixture = Fixture::new("stale-tiles");
    let profiles = [
        ProfileId::default_profile(),
        fixture.profile(1),
        fixture.profile(2),
    ];
    share(&fixture, &profiles);
    let source = fixture.app.focused_window().unwrap();
    let receiver = open_window(&fixture, 100.0);
    let windows = [source.clone(), receiver];
    for window in &windows {
        for profile in &profiles {
            fixture.switch(window, profile);
        }
        fixture.switch(window, &profiles[0]);
    }
    let mut expected = BTreeSet::new();
    for index in 0..4 {
        let url = format!("https://stale-tiles.test/{index}");
        let tab = fixture.open(&source, &url);
        fixture.act(Action::SetPin {
            tab,
            pin: Some(TabPin::TILE),
        });
        expected.insert(url);
    }
    check_shared_tiles(
        &fixture,
        &windows,
        &profiles,
        &expected,
        "before stale snapshot",
    );
    let member = fixture.open(&source, "https://stale-tiles.test/folder");
    let mut stale = (*fixture.state()).clone();
    let missing: BTreeSet<_> = tiles(&fixture, &source, &profiles[0])
        .into_iter()
        .map(|(_, tab)| tab)
        .collect();
    let tabs = Arc::make_mut(&mut stale.tabs);
    for tab in &missing {
        tabs.shift_remove(tab);
    }
    let windows_by_id = Arc::make_mut(&mut stale.windows);
    Arc::make_mut(windows_by_id.get_mut(&source).unwrap())
        .tab_ids
        .retain(|tab| !missing.contains(tab));
    fixture.app.store().replace(stale);
    assert!(tiles(&fixture, &source, &profiles[0]).is_empty());
    fixture.act(Action::GroupTabs {
        tabs: vec![member],
        name: "Sidebar folder".into(),
        pinned: true,
    });
    check_shared_tiles(
        &fixture,
        &windows,
        &profiles,
        &expected,
        "after editing a pinned group from a stale snapshot",
    );
}
