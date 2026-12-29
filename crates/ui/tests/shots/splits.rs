use super::*;

fn split_film_stage() -> (Shot, Vec<TabId>, String) {
    let mut tabs: Vec<TabId> = Vec::new();
    let mut shot = Shot::open(|host, window| tabs = titled_tabs(host, window, 6));
    shot.act(Action::SplitTabs {
        tabs: vec![tabs[1].clone(), tabs[2].clone()],
        orientation: state::model::Orientation::Horizontal,
    });
    shot.act(Action::ActivateTab {
        tab: tabs[4].clone(),
    });
    let split = shot
        .host
        .store()
        .snapshot()
        .split_of(tabs[1].as_str())
        .map(|s| format!("~split:{}", s.id.as_str()))
        .expect("the split");
    (shot, tabs, split)
}

pub(super) fn shoot_the_tab_switcher_over_a_split() {
    let mut tabs: Vec<TabId> = Vec::new();
    let mut shot = Shot::open(|host, window| tabs = titled_tabs(host, window, 4));
    shot.act(Action::UpdateSettings {
        patch: SettingsPatch::new()
            .set("tabSwitcherOrder", "recent")
            .set("tabSwitcherView", "thumbnails"),
        from_sync: false,
    });
    shot.act(Action::SplitTabs {
        tabs: vec![tabs[1].clone(), tabs[2].clone()],
        orientation: state::model::Orientation::Horizontal,
    });
    for tab in [&tabs[3], &tabs[0], &tabs[1], &tabs[2]] {
        shot.act(Action::ActivateTab { tab: tab.clone() });
    }
    shot.cx
        .update_window(shot.handle, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::KeyDown(gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("ctrl-tab").expect("a keystroke"),
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            );
        })
        .expect("the window is open");
    shot.settle();
    assert!(
        ui::sidebar::tab_switcher::is_open(shot.window.as_str()),
        "the switcher stays open while its keys are held"
    );
    shot.save("tab-switcher-split", 0, 2000);
}

pub(super) fn film_a_split_pane_reordered() {
    let (mut shot, _, split) = split_film_stage();
    let a = chip_centre(&mut shot, &split, 0, 2);
    let b = chip_centre(&mut shot, &split, 1, 2);
    let lifted = nudge(a, 14.0, 0.0);
    let mut steps = vec![Step::Down(a), Step::Move(lifted)];
    steps.extend(path(lifted, b, 8));
    steps.push(Step::Wait(8));
    steps.push(Step::Up(b));
    steps.push(Step::Wait(10));
    drive(&mut shot, "split-pane-reorder", steps, 220, 420);
}

pub(super) fn film_a_split_pane_dragged_out() {
    let (mut shot, tabs, split) = split_film_stage();
    let a = chip_centre(&mut shot, &split, 0, 2);
    let onto = nudge(row_centre(&mut shot, tabs[4].as_str()), 0.0, 8.0);
    let lifted = nudge(a, 0.0, 14.0);
    let mut steps = vec![Step::Down(a), Step::Move(lifted)];
    steps.extend(path(lifted, onto, 10));
    steps.push(Step::Wait(8));
    steps.push(Step::Up(onto));
    steps.push(Step::Wait(14));
    drive(&mut shot, "split-pane-drag-out", steps, 220, 420);
}

pub(super) fn film_a_top_app_dragged_into_split_view() {
    let mut tabs: Vec<TabId> = Vec::new();
    let mut shot = Shot::open(|host, window| tabs = titled_tabs(host, window, 4));
    shot.act(Action::SetPin {
        tab: tabs[0].clone(),
        pin: Some(state::model::TabPin::TILE),
    });
    shot.act(Action::ActivateTab {
        tab: tabs[2].clone(),
    });
    let tile = bounds_of(&mut shot, &format!("tile:{}", tabs[0].as_str())).center();
    let page = bounds_of(&mut shot, "page");
    let edge = gpui::point(
        page.origin.x + page.size.width - gpui::px(40.0),
        page.center().y,
    );
    let lifted = nudge(tile, 12.0, 8.0);
    let mut steps = vec![Step::Down(tile), Step::Move(lifted)];
    steps.extend(path(lifted, edge, 16));
    steps.push(Step::Wait(10));
    steps.push(Step::Up(edge));
    steps.push(Step::Wait(30));
    let width = f32::from(page.origin.x + page.size.width) as u32;
    let height = f32::from(page.origin.y + page.size.height) as u32;
    drive(&mut shot, "top-app-split", steps, width, height);
}

pub(super) fn film_a_top_app_held_on_a_sidebar_tab() {
    let mut tabs: Vec<TabId> = Vec::new();
    let mut shot = Shot::open(|host, window| {
        tabs = titled_tabs(host, window, 4);
        host.dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new().set("tabHold", "split"),
            from_sync: false,
        });
    });
    shot.act(Action::SetPin {
        tab: tabs[0].clone(),
        pin: Some(state::model::TabPin::TILE),
    });
    shot.act(Action::ActivateTab {
        tab: tabs[2].clone(),
    });
    let tile = bounds_of(&mut shot, &format!("tile:{}", tabs[0].as_str())).center();
    let (top, left, width) = placed(&mut shot, tabs[2].as_str());
    let height = theme::layout::sidebar::row_height();
    let right = gpui::point(gpui::px(left + width * 0.75), gpui::px(top + height / 2.0));
    let lifted = nudge(tile, 0.0, 12.0);
    let mut steps = vec![Step::Down(tile), Step::Move(lifted)];
    steps.extend(path(lifted, right, 12));
    steps.push(Step::Wait(24));
    steps.push(Step::Move(nudge(right, 1.0, 0.0)));
    steps.push(Step::Wait(4));
    steps.push(Step::Up(nudge(right, 1.0, 0.0)));
    steps.push(Step::Wait(30));
    let page = bounds_of(&mut shot, "page");
    let width = f32::from(page.origin.x + page.size.width) as u32;
    let height = f32::from(page.origin.y + page.size.height) as u32;
    drive(&mut shot, "top-app-sidebar-split", steps, width, height);
}

pub(super) fn shoot_split_top_apps() {
    for appearance in ["light", "dark"] {
        let mut tabs: Vec<TabId> = Vec::new();
        let mut shot = Shot::open(|host, window| {
            host.dispatch(Action::UpdateSettings {
                patch: SettingsPatch::new().set("appearance", appearance),
                from_sync: false,
            });
            for (url, title) in [
                ("https://mail.example/", "Mail"),
                ("https://chat.example/a", "Chat"),
                ("https://chat.example/b", "Chat"),
                ("https://notes.example/", "Notes"),
            ] {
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
                    .expect("a tab id");
                host.dispatch(Action::UpdatePage {
                    tab: tab.clone(),
                    update: state::actions::PageUpdate {
                        title: Some(title.into()),
                        ..Default::default()
                    },
                });
                tabs.push(tab);
            }
        });
        for tab in &tabs[..3] {
            shot.act(Action::SetPin {
                tab: tab.clone(),
                pin: Some(state::model::TabPin::TILE),
            });
        }
        shot.act(Action::SplitTabs {
            tabs: vec![tabs[1].clone(), tabs[2].clone()],
            orientation: state::model::Orientation::Horizontal,
        });
        for (focus, label) in [(1, "left-focused"), (2, "right-focused"), (3, "other-page")] {
            shot.act(Action::ActivateTab {
                tab: tabs[focus].clone(),
            });
            shot.save(&format!("split-top-apps-{appearance}-{label}"), 0, 240);
        }
    }
}

pub(super) fn shoot_a_saved_layout_put_back() {
    let mut tabs: Vec<TabId> = Vec::new();
    let mut shot = Shot::open(|host, window| tabs = titled_tabs(host, window, 9));
    for tab in &tabs[..3] {
        shot.act(Action::SetPin {
            tab: tab.clone(),
            pin: Some(state::model::TabPin::TILE),
        });
    }
    shot.act(Action::AddToTileFolder {
        tabs: vec![tabs[1].clone()],
        onto: tabs[0].clone(),
        before: None,
    });
    shot.act(Action::SetPin {
        tab: tabs[3].clone(),
        pin: Some(state::model::TabPin::Row),
    });
    shot.act(Action::GroupTabs {
        tabs: tabs[4..7].to_vec(),
        name: "Work".into(),
        pinned: false,
    });
    shot.act(Action::GroupTabs {
        tabs: tabs[5..7].to_vec(),
        name: "Specs".into(),
        pinned: false,
    });
    let work = shot
        .host
        .store()
        .snapshot()
        .group_of(tabs[4].as_str())
        .map(|g| g.id.clone())
        .expect("the group");
    shot.act(Action::UpdateGroup {
        group: work,
        patch: state::actions::GroupPatch {
            color: Some(Some(state::groups::GroupColor::Blue)),
            ..Default::default()
        },
    });
    shot.act(Action::SplitTabs {
        tabs: tabs[7..9].to_vec(),
        orientation: state::model::Orientation::Horizontal,
    });
    shot.act(Action::ActivateTab {
        tab: tabs[7].clone(),
    });
    shot.save("restore-layout-saved", 0, 560);
    let saved =
        state::saved_layout::SavedLayout::of(&shot.host.store().snapshot(), &shot.window, None)
            .expect("the window's layout");
    shot.act(Action::CloseTabs {
        tabs: tabs[4..].to_vec(),
        last_closes_window: false,
    });
    for site in ["elsewhere", "another"] {
        shot.act(Action::NewTab {
            window: shot.window.clone(),
            tab: NewTab {
                url: Some(format!("https://{site}.example/")),
                ..NewTab::default()
            },
        });
    }
    shot.save("restore-layout-changed", 0, 560);
    shot.host
        .store()
        .dispatch(Action::RestoreLayout {
            window: shot.window.clone(),
            layout: Box::new(saved),
            close_others: true,
        })
        .expect("the saved layout goes back")
        .layout
        .expect("a restored layout");
    shot.settle();
    shot.save("restore-layout-restored", 0, 560);
}
