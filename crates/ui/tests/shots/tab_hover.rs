use super::*;

pub(super) fn shoot_a_hovered_strip_tab() {
    let mut tabs: Vec<TabId> = Vec::new();
    let mut shot = Shot::open(|host, window| {
        host.dispatch(Action::SetTabLayout {
            window: Some(window.clone()),
            layout: TabLayout::Top,
        });
        for n in 0..12 {
            let outcome = host
                .store()
                .dispatch(Action::NewTab {
                    window: window.clone(),
                    tab: NewTab {
                        url: Some(format!("https://w59.example/{n}")),
                        ..NewTab::default()
                    },
                })
                .expect("a new tab");
            if let Some(tab) = outcome.tab {
                host.dispatch(Action::UpdatePage {
                    tab: tab.clone(),
                    update: state::actions::PageUpdate {
                        title: Some("New Tab Title Long Enough".into()),
                        ..Default::default()
                    },
                });
                tabs.push(tab);
            }
        }
    });
    let hovered = tabs[3].clone();
    let anchor =
        ui::sidebar::strip_hover::with(shot.window.as_str(), |s| s.anchors.get(&hovered).copied())
            .expect("the chip is placed");
    shot.pointer(anchor.center());
    shot.save("strip-hovered-tab", 0, 60);
}

pub(super) fn shoot_the_tab_hover_cards() {
    let variants: [(&str, &str, &str, bool, bool); 8] = [
        ("dark-glass", "dark", "glass", false, false),
        ("dark-classic", "dark", "classic", false, false),
        ("light-glass", "light", "glass", false, false),
        ("light-classic", "light", "classic", false, false),
        ("gradient-dark-glass", "dark", "glass", false, true),
        ("gradient-light-classic", "light", "classic", false, true),
        ("minimalism-dark", "dark", "glass", true, false),
        ("minimalism-light", "light", "classic", true, false),
    ];
    for (name, appearance, style, minimalism, gradient) in variants {
        for strip in [false, true] {
            let mut tabs: Vec<TabId> = Vec::new();
            let mut shot = Shot::open(|host, window| {
                tabs = titled_tabs(host, window, 6);
                host.dispatch(Action::UpdateSettings {
                    patch: SettingsPatch::new()
                        .set("appearance", appearance)
                        .set("spacesFollowAppearance", false)
                        .set("interfaceStyle", style)
                        .set("minimalismMode", minimalism),
                    from_sync: false,
                });
                if gradient {
                    gradient_theme(host, appearance);
                }
                if strip {
                    host.dispatch(Action::SetTabLayout {
                        window: Some(window.clone()),
                        layout: TabLayout::Top,
                    });
                }
            });
            let hovered = tabs[2].clone();
            let at = if strip {
                ui::sidebar::strip_hover::with(shot.window.as_str(), |s| {
                    s.anchors.get(&hovered).copied()
                })
                .expect("the chip is placed")
                .center()
            } else {
                row_centre(&mut shot, hovered.as_str())
            };
            hover_and_rest(&mut shot, at);
            let place = if strip { "strip" } else { "sidebar" };
            shot.save(&format!("hover-card-{place}-{name}"), 0, 360);
        }
    }
}

pub(super) fn shoot_the_bookmarks_bar_on_a_light_site_in_a_dark_window() {
    let mut shot = Shot::open(|host, _| {
        host.dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new()
                .set("bookmarksBar", "always")
                .set("appearance", "dark"),
            from_sync: false,
        });
    });
    let profile = shot
        .host
        .store()
        .snapshot()
        .window(shot.window.as_str())
        .map(|w| ui::bookmarks_bar::bookmark_profile(&w.profile_id))
        .expect("the window's profile");
    edits::add_url_to_bar(
        shot.host.store(),
        &profile,
        "W59 Index",
        "http://127.0.0.1:8753/",
    )
    .expect("a bookmark");
    edits::add_url_to_bar(
        shot.host.store(),
        &profile,
        "W59 Lettered",
        "https://w59.example/",
    )
    .expect("a bookmark");
    let tab = shot
        .host
        .store()
        .snapshot()
        .active_tab(shot.window.as_str())
        .map(|t| t.id.clone())
        .expect("an active tab");
    shot.act(Action::UpdatePage {
        tab,
        update: state::actions::PageUpdate {
            theme_color: Some(Some(theme::RgbaColor::WHITE)),
            ..Default::default()
        },
    });
    shot.save("bookmarks-bar-light-site-dark-window", 0, 110);
}
