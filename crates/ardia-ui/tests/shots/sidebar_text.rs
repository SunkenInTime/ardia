use super::*;

fn window_image(
    shot: &mut Shot,
    handle: AnyWindowHandle,
    width: f32,
    height: f32,
) -> image::RgbaImage {
    shot.cx
        .update_window(handle, |_, window, _| window.refresh())
        .expect("the window is open");
    shot.cx.run_until_parked();
    let image = shot
        .cx
        .capture_screenshot(handle)
        .expect("an offscreen render");
    let scale = image.width() as f32
        / shot
            .cx
            .update_window(handle, |_, window, _| {
                f32::from(window.viewport_size().width)
            })
            .expect("the window is open");
    let w = ((width * scale) as u32).min(image.width());
    let h = ((height * scale) as u32).min(image.height());
    image::imageops::crop_imm(&image, 0, 0, w, h).to_image()
}

const REVEAL_FLASH_OUTLASTED: std::time::Duration = std::time::Duration::from_secs(2);

fn sidebar_text_stage(appearance: &str, minimalism: bool) -> (Shot, AnyWindowHandle) {
    use ardia_ui::settings::{SettingsDestination, request};
    let mut shot = Shot::open(|host, window| {
        host.dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new()
                .set("appearance", appearance)
                .set("minimalismMode", minimalism),
            from_sync: false,
        });
        let mut tabs = Vec::new();
        for (url, title) in [
            ("https://mail.example/", "Mail"),
            ("https://calendar.example/", "Calendar"),
            ("https://chat.example/", "Chat"),
            (
                "https://docs.example/plan",
                "Quarterly planning: goals, owners and dates",
            ),
            ("https://docs.example/review", "Design review notes"),
            ("https://docs.example/spec", "Sidebar spec"),
            (
                "https://news.example/",
                "Morning news: the week ahead in tech",
            ),
            ("https://recipes.example/", "Weeknight recipes"),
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
                update: ardia_state::actions::PageUpdate {
                    title: Some(title.into()),
                    ..Default::default()
                },
            });
            tabs.push(tab);
        }
        for tab in &tabs[..3] {
            host.dispatch(Action::SetPin {
                tab: tab.clone(),
                pin: Some(ardia_state::model::TabPin::TILE),
            });
        }
        host.dispatch(Action::GroupTabs {
            tabs: tabs[3..6].to_vec(),
            name: "Work".into(),
            pinned: false,
        });
        host.dispatch(Action::GroupTabs {
            tabs: tabs[4..6].to_vec(),
            name: "Design".into(),
            pinned: false,
        });
        host.dispatch(Action::ActivateTab {
            tab: tabs[4].clone(),
        });
    });
    let shared: Arc<dyn UiHost> = shot.host.clone();
    let settings = shot
        .cx
        .update(|cx| {
            request(
                SettingsDestination {
                    reveal: Some("appearance.sidebarTextSize"),
                    ..SettingsDestination::pane(Pane::Appearance)
                },
                cx,
            );
            ardia_ui::open_settings_window(shared, cx)
        })
        .expect("settings open");
    paint_groups_like_a_real_window(&mut shot.cx, settings);
    shot.settle();
    ardia_ui::sidebar::motion_clock::advance(REVEAL_FLASH_OUTLASTED);
    shot.settle();
    (shot, settings)
}

fn sidebar_text_frame(shot: &mut Shot, settings: AnyWindowHandle, name: &str, n: usize) {
    shot.settle();
    let main = shot.handle;
    let browser = window_image(shot, main, 300.0, 600.0);
    let pane = window_image(shot, settings, 820.0, 600.0);
    let height = browser.height().max(pane.height());
    let mut frame = image::RgbaImage::from_pixel(
        browser.width() + pane.width(),
        height,
        image::Rgba([128, 128, 128, 255]),
    );
    image::imageops::overlay(&mut frame, &browser, 0, 0);
    image::imageops::overlay(&mut frame, &pane, i64::from(browser.width()), 0);
    let dir = shots_dir();
    let label = shot_label();
    let path = dir.join(format!("{name}-{label}-{n:02}.png"));
    frame.save(&path).expect("the png is written");
    eprintln!("wrote {}", path.display());
}

pub(super) fn film_sidebar_text_sizes() {
    let walk = [
        serde_json::json!("default"),
        serde_json::json!(11),
        serde_json::json!(12),
        serde_json::json!("default"),
        serde_json::json!(14),
        serde_json::json!("large"),
        serde_json::json!(16),
        serde_json::json!("larger"),
        serde_json::json!(18),
        serde_json::json!(19),
        serde_json::json!(20),
    ];
    for appearance in ["light", "dark"] {
        let (mut shot, settings) = sidebar_text_stage(appearance, false);
        for (n, size) in walk.iter().enumerate() {
            shot.host.dispatch(Action::UpdateSettings {
                patch: SettingsPatch::new().set("sidebarTextSize", size.clone()),
                from_sync: false,
            });
            sidebar_text_frame(
                &mut shot,
                settings,
                &format!("sidebar-text-size-{appearance}"),
                n,
            );
        }
    }
    let (mut shot, settings) = sidebar_text_stage("light", true);
    for (n, size) in [serde_json::json!(11), serde_json::json!(20)]
        .iter()
        .enumerate()
    {
        shot.host.dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new().set("sidebarTextSize", size.clone()),
            from_sync: false,
        });
        sidebar_text_frame(&mut shot, settings, "sidebar-text-size-minimalism", n);
    }
}
