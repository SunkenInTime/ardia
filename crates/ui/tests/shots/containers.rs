use super::*;

const CONTAINER_PAGES: [(&str, &str, Option<usize>); 5] = [
    ("https://mail.example.com/", "Work Inbox", Some(1)),
    ("https://bank.example.com/", "Checking Account", Some(2)),
    ("https://shop.example.com/", "Shopping Cart", Some(3)),
    ("https://docs.example.com/", "Team Docs", None),
    ("https://home.example.com/", "Family Photos", Some(0)),
];

fn container_tabs(host: &MockUiHost, window: &WindowId) {
    let snapshot = host.store().snapshot();
    let profile = snapshot
        .window(window.as_str())
        .map(|w| w.profile_id.clone())
        .expect("the window's profile");
    let containers: Vec<state::ContainerId> = snapshot
        .profile(profile.as_str())
        .map(|p| p.containers.iter().map(|c| c.id.clone()).collect())
        .unwrap_or_default();
    for (url, title, container) in CONTAINER_PAGES {
        let tab = host
            .store()
            .dispatch(Action::NewTab {
                window: window.clone(),
                tab: NewTab {
                    url: Some(url.into()),
                    ..NewTab::default()
                },
            })
            .expect("a new tab")
            .tab
            .expect("its id");
        host.dispatch(Action::UpdatePage {
            tab: tab.clone(),
            update: state::actions::PageUpdate {
                title: Some(title.into()),
                ..Default::default()
            },
        });
        if let Some(index) = container {
            host.dispatch(Action::MoveTabToContainer {
                tab,
                container: containers.get(index).cloned(),
            });
        }
    }
}

pub(super) fn shoot_tab_containers() {
    for appearance in ["light", "dark"] {
        for indicator in ["tint", "lines", "glossy"] {
            for (layout, name, height) in [
                (TabLayout::Sidebar, "vertical", 420),
                (TabLayout::Top, "horizontal", 60),
            ] {
                let mut shot = Shot::open(|host, window| {
                    host.dispatch(Action::UpdateSettings {
                        patch: SettingsPatch::new()
                            .set("appearance", appearance)
                            .set("containerIndicator", indicator),
                        from_sync: false,
                    });
                    host.dispatch(Action::SetTabLayout {
                        window: Some(window.clone()),
                        layout,
                    });
                    container_tabs(host, window);
                });
                shot.save(
                    &format!("tab-containers-{name}-{appearance}-{indicator}"),
                    0,
                    height,
                );
            }
        }
        let mut shot = settings_shot("en", Pane::Profiles);
        shot.act(Action::UpdateSettings {
            patch: SettingsPatch::new().set("appearance", appearance),
            from_sync: false,
        });
        let (top, height) = reveal(&mut shot, "setting:profiles.containers");
        shot.save(&format!("settings-containers-{appearance}"), top, height);
    }
}
