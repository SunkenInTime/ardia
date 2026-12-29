use super::*;

pub(super) fn shoot_sleeping_and_live_tabs_side_by_side() {
    let titles = [
        "Inbox (live)",
        "Quarterly plan (sleeping)",
        "Design review (live)",
        "Release notes (sleeping)",
        "Team calendar (sleeping)",
        "Docs home (live)",
    ];
    for appearance in ["light", "dark"] {
        for (layout, name, width, height) in [
            (TabLayout::Sidebar, "sidebar", 260, 330),
            (TabLayout::Top, "top", 1100, 48),
        ] {
            let mut tabs: Vec<TabId> = Vec::new();
            let mut shot = Shot::open(|host, window| {
                host.dispatch(Action::SetTabLayout {
                    window: Some(window.clone()),
                    layout,
                });
                host.dispatch(Action::UpdateSettings {
                    patch: SettingsPatch::new()
                        .set("appearance", appearance)
                        .set("fadeUnloadedTabs", true)
                        .set("strikeSleepingTabs", false),
                    from_sync: false,
                });
                for (n, title) in titles.iter().enumerate() {
                    let tab = host
                        .store()
                        .dispatch(Action::NewTab {
                            window: window.clone(),
                            tab: NewTab {
                                url: Some(format!("https://sleeping{n}.example/")),
                                ..NewTab::default()
                            },
                        })
                        .expect("a new tab")
                        .tab;
                    if let Some(tab) = tab {
                        host.dispatch(Action::UpdatePage {
                            tab: tab.clone(),
                            update: state::actions::PageUpdate {
                                title: Some((*title).into()),
                                ..Default::default()
                            },
                        });
                        tabs.push(tab);
                    }
                }
            });
            shot.act(Action::SleepTabs {
                tabs: vec![tabs[1].clone(), tabs[3].clone(), tabs[4].clone()],
            });
            shot.film_frame(
                &format!("sleeping-tabs-{name}-{appearance}"),
                0,
                width,
                height,
            );
        }
    }
}

pub(super) fn shoot_tab_speakers() {
    for (look, surface) in [
        ("light", "row"),
        ("dark", "row"),
        ("light", "strip"),
        ("dark", "strip"),
        ("light", "tile"),
        ("dark", "tile"),
    ] {
        let mut tabs: Vec<TabId> = Vec::new();
        let mut shot = Shot::open(|host, window| {
            tabs = titled_tabs(host, window, 3);
            host.dispatch(Action::UpdateSettings {
                patch: SettingsPatch::new()
                    .set("appearance", look)
                    .set("showTopAppBadges", true),
                from_sync: false,
            });
            host.dispatch(Action::SetTabLayout {
                window: Some(window.clone()),
                layout: if surface == "strip" {
                    TabLayout::Top
                } else {
                    TabLayout::Sidebar
                },
            });
            if surface == "tile" {
                host.dispatch(Action::SetPin {
                    tab: tabs[0].clone(),
                    pin: Some(state::model::TabPin::TILE),
                });
            }
            for tab in &tabs[..2] {
                host.dispatch(Action::UpdatePage {
                    tab: tab.clone(),
                    update: state::actions::PageUpdate {
                        audible: Some(true),
                        ..Default::default()
                    },
                });
            }
        });
        let (width, height) = if surface == "strip" {
            (900, 60)
        } else {
            (260, 300)
        };
        let name = format!("speaker-{surface}-{look}");
        let target = tabs[0].clone();
        let speaker = bounds_of(&mut shot, &format!("{surface}-mute:{target}"));
        shot.pointer(speaker.center());
        shot.film_frame(&name, 0, width, height);
        press(&mut shot, speaker.center());
        shot.pointer(speaker.center());
        shot.film_frame(&name, 1, width, height);
        let state = shot.host.store().snapshot();
        eprintln!(
            "{name}: muted {} selected {}",
            state.tab(target.as_str()).is_some_and(|t| t.muted),
            state
                .active_tab(shot.window.as_str())
                .is_some_and(|t| t.id == target)
        );
    }
}

fn pick_and_reopen(shot: &mut Shot, name: &str, item: &str, reopen_at: Point<Pixels>) {
    let Some(bounds) = drawn(shot, item) else {
        eprintln!("{name}: {item} is not in the menu");
        return;
    };
    press(shot, bounds.center());
    shot.film_frame(&format!("{name}-slept"), 0, 300, 260);
    right_click(shot, reopen_at);
    shot.film_frame(&format!("{name}-reopened"), 0, 560, 620);
}

pub(super) fn shoot_bulk_sleep_tab_menus() {
    for appearance in ["light", "dark"] {
        let mut tabs: Vec<TabId> = Vec::new();
        let mut shot = Shot::open(|host, window| {
            tabs = tabs_awake_in_chromium(host, window, appearance, TabLayout::Sidebar)
        });
        let background = row_centre(&mut shot, tabs[2].as_str());
        right_click(&mut shot, background);
        let name = format!("bulk-sleep-sidebar-one-{appearance}");
        shot.film_frame(&name, 0, 560, 620);
        pick_and_reopen(&mut shot, &name, "menu-sleepOthers", background);

        let mut tabs: Vec<TabId> = Vec::new();
        let mut shot = Shot::open(|host, window| {
            tabs = tabs_awake_in_chromium(host, window, appearance, TabLayout::Sidebar)
        });
        shot.act(Action::SelectTabs {
            window: shot.window.clone(),
            tabs: vec![tabs[0].clone(), tabs[2].clone()],
        });
        let selected = row_centre(&mut shot, tabs[2].as_str());
        right_click(&mut shot, selected);
        let name = format!("bulk-sleep-sidebar-selection-{appearance}");
        shot.film_frame(&name, 0, 560, 620);
        pick_and_reopen(&mut shot, &name, "menu-sleepOthers", selected);

        let mut tabs: Vec<TabId> = Vec::new();
        let mut shot = Shot::open(|host, window| {
            tabs = tabs_awake_in_chromium(host, window, appearance, TabLayout::Sidebar)
        });
        shot.act(Action::SetTabLayout {
            window: Some(shot.window.clone()),
            layout: TabLayout::Top,
        });
        shot.act(Action::SelectTabs {
            window: shot.window.clone(),
            tabs: vec![tabs[1].clone(), tabs[3].clone()],
        });
        let chip = ui::sidebar::strip_hover::with(shot.window.as_str(), |s| {
            s.anchors.get(&tabs[3]).copied()
        })
        .expect("the chip is placed")
        .center();
        right_click(&mut shot, chip);
        let name = format!("bulk-sleep-strip-selection-{appearance}");
        shot.film_frame(&name, 0, 1400, 360);
        if let Some(bounds) = drawn(&mut shot, "menu-sleep") {
            press(&mut shot, bounds.center());
            shot.film_frame(&format!("{name}-slept"), 0, 1400, 60);
        }
    }
}

pub(super) fn shoot_mute_tab_and_mute_site_after_a_relaunch() {
    for appearance in ["light", "dark"] {
        let mut tabs: Vec<TabId> = Vec::new();
        let shot = Shot::open(|host, window| {
            tabs = tabs_awake_in_chromium(host, window, appearance, TabLayout::Sidebar);
            for (tab, title) in tabs.iter().zip(["Radio", "Podcast", "Docs", "Radio again"]) {
                host.dispatch(Action::UpdatePage {
                    tab: tab.clone(),
                    update: state::actions::PageUpdate {
                        title: Some(title.into()),
                        ..Default::default()
                    },
                });
            }
            host.dispatch(Action::UpdatePage {
                tab: tabs[3].clone(),
                update: state::actions::PageUpdate {
                    url: Some("https://bulk-sleep0.example/later".into()),
                    ..Default::default()
                },
            });
            host.dispatch(Action::SetSiteMuted {
                tab: tabs[0].clone(),
                muted: true,
            });
            host.dispatch(Action::SetMuted {
                tab: tabs[1].clone(),
                muted: true,
            });
        });
        let mut shot = shot.relaunched();
        let name = format!("mute-relaunched-sidebar-{appearance}");
        shot.film_frame(&name, 0, 300, 330);
        let docs = row_centre(&mut shot, tabs[2].as_str());
        right_click(&mut shot, docs);
        shot.film_frame(&format!("mute-menu-plain-tab-{appearance}"), 0, 560, 620);
        key(&mut shot, "escape");
        let podcast = row_centre(&mut shot, tabs[1].as_str());
        right_click(&mut shot, podcast);
        shot.film_frame(&format!("mute-menu-muted-tab-{appearance}"), 0, 560, 620);
        key(&mut shot, "escape");
        let radio = row_centre(&mut shot, tabs[3].as_str());
        right_click(&mut shot, radio);
        shot.film_frame(&format!("mute-menu-muted-site-{appearance}"), 0, 560, 620);
    }
}
