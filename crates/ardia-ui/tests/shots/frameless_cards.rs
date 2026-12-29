use super::*;

const WHOLE_WINDOW: (u32, u32) = (2000, 2000);

fn named(name: &str, rounded: bool) -> String {
    format!("{name}-{}", if rounded { "rounded" } else { "square" })
}

fn frameless_window(rounded: bool) -> (Shot, Vec<TabId>) {
    let mut tabs: Vec<TabId> = Vec::new();
    let shot = Shot::open(|host, window| {
        tabs = titled_tabs(host, window, 6);
        host.dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new()
                .set("appearance", "light")
                .set("pageFrame", 0)
                .set("roundedCorners", rounded),
            from_sync: false,
        });
    });
    (shot, tabs)
}

pub(super) fn film_the_hidden_sidebar_sliding_out_of_a_frameless_window() {
    let away = gpui::point(gpui::px(480.), gpui::px(420.));
    let edge = gpui::point(gpui::px(1.), gpui::px(420.));
    let on_sidebar = gpui::point(gpui::px(90.), gpui::px(420.));
    for rounded in [false, true] {
        let (mut shot, _) = frameless_window(rounded);
        let window = shot.window.clone();
        shot.act(Action::ToggleSidebar { window });
        let mut n = 0;
        for (at, frames) in [(away, 8), (edge, 2), (on_sidebar, 40), (away, 50)] {
            mouse(
                &mut shot,
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: at,
                    pressed_button: None,
                    modifiers: Modifiers::none(),
                }),
            );
            for _ in 0..frames {
                let name = named("frameless-sidebar", rounded);
                shot.film_frame(&name, n, WHOLE_WINDOW.0, WHOLE_WINDOW.1);
                ardia_ui::sidebar::motion_clock::advance(FRAME);
                n += 1;
            }
        }
    }
}

pub(super) fn film_the_page_beside_the_docked_sidebar() {
    for rounded in [false, true] {
        let (mut shot, _) = frameless_window(rounded);
        let window = shot.window.clone();
        shot.settle();
        shot.save(&named("frameless-page", rounded), 0, WHOLE_WINDOW.1);
        let mut n = 0;
        for frames in [20, 20] {
            shot.host.dispatch(Action::ToggleSidebar {
                window: window.clone(),
            });
            shot.cx.run_until_parked();
            for _ in 0..frames {
                let name = named("frameless-dock", rounded);
                shot.film_frame(&name, n, WHOLE_WINDOW.0, WHOLE_WINDOW.1);
                ardia_ui::sidebar::motion_clock::advance(FRAME);
                n += 1;
            }
        }
    }
}

pub(super) fn shoot_the_split_beside_the_docked_sidebar() {
    for rounded in [false, true] {
        let (mut shot, tabs) = frameless_window(rounded);
        shot.act(Action::SplitTabs {
            tabs: vec![tabs[4].clone(), tabs[5].clone()],
            orientation: ardia_state::model::Orientation::Horizontal,
        });
        shot.save(&named("frameless-split", rounded), 0, WHOLE_WINDOW.1);
    }
}

pub(super) fn shoot_peek_in_a_frameless_window() {
    for rounded in [false, true] {
        let (mut shot, _) = frameless_window(rounded);
        let window = shot.window.clone();
        shot.act(Action::OpenPeek {
            window,
            url: "https://peek.example/page".into(),
            source: None,
        });
        shot.settle();
        shot.save(&named("frameless-peek", rounded), 0, WHOLE_WINDOW.1);
    }
}

pub(super) fn shoot_the_rounded_corners_row_in_settings() {
    for (frame, borderless) in [(9, false), (0, true)] {
        let mut shot = Shot::settings(
            Pane::Appearance,
            SettingsPatch::new()
                .set("appearance", "light")
                .set("borderlessMode", borderless),
            |_| {},
        );
        settings::reveal_setting(&mut shot, "appearance.pageFrame");
        let (top, height) = reveal(&mut shot, "setting:appearance.pageFrame");
        shot.save(
            &format!("settings-page-frame-{frame}"),
            top.saturating_sub(60),
            height + 260,
        );
    }
}
