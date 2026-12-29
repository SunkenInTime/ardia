use super::*;

fn native_edge(shot: &mut Shot, at: Point<Pixels>, over: bool) {
    let scale = ui::scale::current();
    let window = shot.window.clone();
    shot.host.native_sidebar_edge(
        &window,
        ui::sidebar::edge_peek::SidebarEdgeEvent {
            over,
            point: [f32::from(at.x) * scale, f32::from(at.y) * scale],
            ..Default::default()
        },
    );
    shot.settle();
}

fn page_full_screen(shot: &mut Shot, on: bool) {
    let tab = shot
        .host
        .store()
        .snapshot()
        .active_tab(shot.window.as_str())
        .expect("an active tab")
        .id
        .clone();
    shot.act(Action::UpdatePage {
        tab,
        update: state::actions::PageUpdate {
            fullscreen: Some(on),
            ..Default::default()
        },
    });
}

pub(super) fn shoot_the_full_screen_edge_sidebar_dismissed() {
    for (how, address_bar) in [("command-s", "toolbar"), ("hide-button", "sidebar")] {
        let mut shot = Shot::open(|host, window| {
            titled_tabs(host, window, 5);
        });
        shot.act(Action::UpdateSettings {
            patch: SettingsPatch::new().set("addressBar", address_bar),
            from_sync: false,
        });
        let window = shot.window.clone();
        shot.act(Action::ToggleSidebar { window });
        page_full_screen(&mut shot, true);
        let edge = gpui::point(gpui::px(1.0), gpui::px(300.0));
        shot.pointer(gpui::point(gpui::px(600.0), gpui::px(300.0)));
        shot.pointer(edge);
        shot.save(
            &format!("full-screen-edge-sidebar-{how}-1-revealed"),
            0,
            2000,
        );
        if address_bar == "sidebar" {
            let button = bounds_of(&mut shot, "arc-sidebar-toggle").center();
            shot.pointer(button);
            mouse(
                &mut shot,
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: button,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                    first_mouse: false,
                }),
            );
            mouse(
                &mut shot,
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: button,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                }),
            );
            native_edge(&mut shot, button, false);
        } else {
            key(&mut shot, "cmd-s");
            native_edge(&mut shot, edge, true);
        }
        shot.save(
            &format!("full-screen-edge-sidebar-{how}-2-pressed"),
            0,
            2000,
        );
        page_full_screen(&mut shot, false);
        shot.pointer(gpui::point(gpui::px(600.0), gpui::px(300.0)));
        native_edge(
            &mut shot,
            gpui::point(gpui::px(600.0), gpui::px(300.0)),
            false,
        );
        shot.save(
            &format!("full-screen-edge-sidebar-{how}-3-left-full-screen"),
            0,
            2000,
        );
    }
}

pub(super) fn film_the_sidebar_closing() {
    let mut tabs: Vec<TabId> = Vec::new();
    let mut shot = Shot::open(|host, window| tabs = titled_tabs(host, window, 6));
    shot.act(Action::ActivateTab {
        tab: tabs[3].clone(),
    });
    let window = shot.window.clone();
    roll(
        &mut shot,
        Film {
            name: "sidebar-close",
            lead: None,
            act: Action::ToggleSidebar { window },
            frames: 14,
            width: 260,
            height: 460,
        },
    );
}

fn classic_grain_window() -> Shot {
    Shot::open(|host, window| {
        titled_tabs(host, window, 6);
        host.dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new()
                .set("appearance", "dark")
                .set("spacesFollowAppearance", false),
            from_sync: false,
        });
        gradient_theme(host, "dark");
        host.dispatch(Action::SetTabLayout {
            window: Some(window.clone()),
            layout: TabLayout::Top,
        });
    })
}

const CLASSIC_FILM: (u32, u32) = (2000, 2000);

pub(super) fn film_classic_tabs_hiding_and_showing() {
    let mut shot = classic_grain_window();
    let window = shot.window.clone();
    for name in ["classic-tabs-hide", "classic-tabs-show"] {
        roll(
            &mut shot,
            Film {
                name,
                lead: None,
                act: Action::ToggleSidebar {
                    window: window.clone(),
                },
                frames: 24,
                width: CLASSIC_FILM.0,
                height: CLASSIC_FILM.1,
            },
        );
    }
}

pub(super) fn film_the_classic_strip_peeking_from_the_top_edge() {
    let mut shot = classic_grain_window();
    let window = shot.window.clone();
    shot.act(Action::ToggleSidebar { window });
    let name = "classic-strip-peek";
    let frame = std::time::Duration::from_micros(16_667);
    let away = gpui::point(gpui::px(480.), gpui::px(420.));
    let edge = gpui::point(gpui::px(480.), gpui::px(2.));
    let on_strip = gpui::point(gpui::px(480.), gpui::px(24.));
    ui::sidebar::motion_clock::step_by_hand();
    let mut n = 0;
    for (at, frames) in [(away, 8), (edge, 2), (on_strip, 30), (away, 40)] {
        mouse(
            &mut shot,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at,
                pressed_button: None,
                modifiers: Modifiers::none(),
            }),
        );
        for _ in 0..frames {
            shot.film_frame(name, n, CLASSIC_FILM.0, CLASSIC_FILM.1);
            ui::sidebar::motion_clock::advance(frame);
            n += 1;
        }
    }
    ui::sidebar::motion_clock::run_freely();
}
