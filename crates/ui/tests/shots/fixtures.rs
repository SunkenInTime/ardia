use super::*;

pub(super) fn gradient_theme(host: &MockUiHost, appearance: &str) {
    let theme: Arc<theme::ProfileTheme> = Arc::new(
        serde_json::from_value(serde_json::json!({
            "angle": 90, "grain": 0.4, "intensity": 1, "mode": appearance,
            "texture": "grain", "translucency": 0,
            "stops": [
                {"color": {"a": 1, "r": 0.18, "g": 0.62, "b": 0.36}, "x": 0.1, "y": 0.5},
                {"color": {"a": 1, "r": 0.22, "g": 0.38, "b": 0.86}, "x": 0.9, "y": 0.5}
            ]
        }))
        .expect("a profile theme"),
    );
    let profiles: Vec<state::ProfileId> = host.store().snapshot().profile_order.to_vec();
    for profile in profiles {
        host.dispatch(Action::UpdateProfile {
            profile,
            patch: state::ProfilePatch {
                theme: Some(Some(Arc::clone(&theme))),
                ..Default::default()
            },
        });
    }
}

pub(super) fn hover_and_rest(shot: &mut Shot, at: Point<Pixels>) {
    shot.pointer(at);
    shot.pointer(gpui::point(at.x + gpui::px(2.), at.y));
    for _ in 0..20 {
        shot.cx.advance_clock(std::time::Duration::from_millis(100));
        shot.settle();
    }
}

pub(super) fn titled_tabs(host: &MockUiHost, window: &WindowId, count: usize) -> Vec<TabId> {
    host.dispatch(Action::UpdateSettings {
        patch: SettingsPatch::new()
            .set("newTabPosition", "nextToCurrent")
            .set("appearance", "dark"),
        from_sync: false,
    });
    (0..count)
        .filter_map(|n| {
            let tab = host
                .store()
                .dispatch(Action::NewTab {
                    window: window.clone(),
                    tab: NewTab {
                        url: Some(format!("https://w63.example/{n}")),
                        ..NewTab::default()
                    },
                })
                .expect("a new tab")
                .tab?;
            host.dispatch(Action::UpdatePage {
                tab: tab.clone(),
                update: state::actions::PageUpdate {
                    title: Some(format!("Tab {}", n + 1)),
                    ..Default::default()
                },
            });
            Some(tab)
        })
        .collect()
}

pub(super) fn settings_shot(language: &str, pane: Pane) -> Shot {
    Shot::settings(
        pane,
        SettingsPatch::new()
            .set("appearance", "light")
            .set("language", language),
        |_| {},
    )
}

pub(super) fn reveal(shot: &mut Shot, selector: &str) -> (u32, u32) {
    let bounds = |shot: &mut Shot, selector: &str| {
        shot.cx
            .update_window(shot.handle, |_, window, _| window.debug_bounds(selector))
            .expect("the window is open")
    };
    for _ in 0..16 {
        let viewport = bounds(shot, "settings-card").expect("the settings card");
        let target = bounds(shot, selector);
        if target.is_some_and(|t| {
            t.origin.y >= viewport.origin.y
                && t.origin.y + t.size.height <= viewport.origin.y + viewport.size.height
        }) {
            break;
        }
        let center = viewport.center();
        shot.cx
            .update_window(shot.handle, |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::Scroll(gpui::ScrollEvent {
                        position: center,
                        delta: gpui::ScrollDelta::Pixels(Point {
                            x: Pixels::from(0.0),
                            y: Pixels::from(-300.0),
                        }),
                        ..Default::default()
                    }),
                    cx,
                );
            })
            .expect("the window is open");
        shot.settle();
    }
    let target = bounds(shot, selector).expect("the row is drawn");
    let top = (f32::from(target.origin.y) - 90.0).max(0.0) as u32;
    (top, f32::from(target.size.height) as u32 + 240)
}

pub(super) fn save_around(shot: &mut Shot, name: &str, selectors: &[&str]) {
    for _ in 0..10 {
        shot.cx.advance_clock(std::time::Duration::from_millis(100));
        shot.settle();
    }
    let image = shot
        .cx
        .capture_screenshot(shot.handle)
        .expect("an offscreen render");
    let (viewport, found) = shot
        .cx
        .update_window(shot.handle, |_, window, _| {
            (
                f32::from(window.viewport_size().width),
                selectors
                    .iter()
                    .filter_map(|selector| window.debug_bounds(selector))
                    .collect::<Vec<_>>(),
            )
        })
        .expect("the window is open");
    let scale = image.width() as f32 / viewport;
    let margin = 16.0;
    let left = found
        .iter()
        .map(|b| f32::from(b.origin.x))
        .fold(f32::MAX, f32::min)
        - margin;
    let top = found
        .iter()
        .map(|b| f32::from(b.origin.y))
        .fold(f32::MAX, f32::min)
        - margin;
    let right = found
        .iter()
        .map(|b| f32::from(b.origin.x + b.size.width))
        .fold(0.0, f32::max)
        + margin;
    let bottom = found
        .iter()
        .map(|b| f32::from(b.origin.y + b.size.height))
        .fold(0.0, f32::max)
        + margin;
    let x = (left.max(0.0) * scale) as u32;
    let y = (top.max(0.0) * scale) as u32;
    let w = (((right - left.max(0.0)) * scale) as u32).min(image.width() - x);
    let h = (((bottom - top.max(0.0)) * scale) as u32).min(image.height() - y);
    let crop = image::imageops::crop_imm(&image, x, y, w, h).to_image();
    let dir = shots_dir();
    let label = shot_label();
    let path = dir.join(format!("{name}-{label}.png"));
    crop.save(&path).expect("the png is written");
    eprintln!("wrote {}", path.display());
}

pub(super) fn tabs_awake_in_chromium(
    host: &MockUiHost,
    window: &WindowId,
    appearance: &str,
    layout: TabLayout,
) -> Vec<TabId> {
    host.dispatch(Action::SetTabLayout {
        window: Some(window.clone()),
        layout,
    });
    host.dispatch(Action::UpdateSettings {
        patch: SettingsPatch::new()
            .set("appearance", appearance)
            .set("fadeUnloadedTabs", true),
        from_sync: false,
    });
    let titles = ["Inbox", "Quarterly plan", "Design review", "Release notes"];
    let tabs: Vec<TabId> = titles
        .iter()
        .enumerate()
        .filter_map(|(n, title)| {
            let tab = host
                .store()
                .dispatch(Action::NewTab {
                    window: window.clone(),
                    tab: NewTab {
                        url: Some(format!("https://bulk-sleep{n}.example/")),
                        ..NewTab::default()
                    },
                })
                .expect("a new tab")
                .tab?;
            host.dispatch(Action::UpdatePage {
                tab: tab.clone(),
                update: state::actions::PageUpdate {
                    title: Some((*title).into()),
                    engine_tab_id: Some(Some(format!("engine-{n}"))),
                    ..Default::default()
                },
            });
            Some(tab)
        })
        .collect();
    host.dispatch(Action::ActivateTab {
        tab: tabs[0].clone(),
    });
    tabs
}
