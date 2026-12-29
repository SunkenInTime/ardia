use super::*;

use theme::theme_file::{BaseThemeHere, base_theme_here, parse_theme_file};

fn theme_here(roles: serde_json::Value) -> BaseThemeHere {
    let parsed = parse_theme_file("film.json", &roles.to_string());
    assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);
    base_theme_here(parsed.roles)
}

fn hold(shot: &mut Shot, name: &str, n: &mut usize, frames: usize, width: u32, height: u32) {
    for _ in 0..frames {
        ui::sidebar::motion_clock::advance(FRAME);
        shot.cx.advance_clock(FRAME);
        shot.film_frame(name, *n, width, height);
        *n += 1;
    }
}

fn glide_to(shot: &mut Shot, to: Point<Pixels>, from: &mut Point<Pixels>, film: Film<'_>) {
    let Film {
        name,
        n,
        frames,
        width,
        height,
    } = film;
    let start = *from;
    for step in 1..=frames {
        let t = step as f32 / frames as f32;
        let at = gpui::point(
            start.x + (to.x - start.x) * t,
            start.y + (to.y - start.y) * t,
        );
        mouse(
            shot,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at,
                pressed_button: None,
                modifiers: Modifiers::none(),
            }),
        );
        hold(shot, name, n, 1, width, height);
    }
    *from = to;
}

struct Film<'a> {
    name: &'a str,
    n: &'a mut usize,
    frames: usize,
    width: u32,
    height: u32,
}

pub(super) fn film_menu_hover_under_a_theme_file() {
    let _theme = theme_here(serde_json::json!({
        "dark": {"rowHover": "#4A4FD8B3"},
        "light": {"rowHover": "#D84A8F59"}
    }));
    for appearance in ["dark", "light"] {
        let mut tabs: Vec<TabId> = Vec::new();
        let mut shot = Shot::open(|host, window| {
            tabs = tabs_awake_in_chromium(host, window, appearance, TabLayout::Sidebar);
            host.dispatch(Action::UpdateSettings {
                patch: SettingsPatch::new()
                    .set("interfaceStyle", "classic")
                    .set("spacesFollowAppearance", false),
                from_sync: false,
            });
        });
        let row = row_centre(&mut shot, tabs[2].as_str());
        right_click(&mut shot, row);
        let first = bounds_of(&mut shot, "menu-sleep");
        let name = format!("theme-menu-hover-{appearance}");
        let (width, height) = (760, 720);
        let mut n = 0;
        let mut pointer = row;
        hold(&mut shot, &name, &mut n, 12, width, height);
        let x = first.center().x;
        let top = first.center().y;
        for (dy, frames) in [(0., 14), (-66., 14), (-132., 14), (-33., 12), (0., 12)] {
            glide_to(
                &mut shot,
                gpui::point(x, top + gpui::px(dy)),
                &mut pointer,
                Film {
                    name: &name,
                    n: &mut n,
                    frames,
                    width,
                    height,
                },
            );
            hold(&mut shot, &name, &mut n, 10, width, height);
        }
    }
}

pub(super) fn film_little_ardia_find_under_a_theme_file() {
    let _theme = theme_here(serde_json::json!({
        "dark": {
            "popoverFill": "#ECE8F6", "popoverTint": "#ECE8F6F2", "textPrimary": "#231B4A", "placeholder": "#231B4A8C"
        },
        "light": {
            "popoverFill": "#26222F", "popoverTint": "#26222FF2", "textPrimary": "#F4F0FF", "placeholder": "#F4F0FF8C"
        }
    }));
    for appearance in ["dark", "light"] {
        let mut shot = super::little_ardia::little_shot("https://docs.example/guide");
        shot.act(Action::UpdateSettings {
            patch: SettingsPatch::new()
                .set("appearance", appearance)
                .set("interfaceStyle", "classic")
                .set("spacesFollowAppearance", false),
            from_sync: false,
        });
        let (width, height) = shot
            .cx
            .update_window(shot.handle, |_, window, _| {
                let size = window.viewport_size();
                (f32::from(size.width) as u32, f32::from(size.height) as u32)
            })
            .expect("the window is open");
        let height = height.min(220);
        let name = format!("theme-find-{appearance}");
        let mut n = 0;
        type_into(&mut shot, "cmd-f");
        hold(&mut shot, &name, &mut n, 30, width, height);
        for keys in [
            "c", "u", "s", "t", "o", "m", "space", "t", "h", "e", "m", "e",
        ] {
            type_into(&mut shot, keys);
            hold(&mut shot, &name, &mut n, 4, width, height);
        }
        hold(&mut shot, &name, &mut n, 40, width, height);
    }
}

fn type_into(shot: &mut Shot, keys: &'static str) {
    let keystroke =
        gpui::Keystroke::parse(keys).unwrap_or_else(|_| panic!("{keys} is a keystroke"));
    shot.cx
        .update_window(shot.handle, |_, window, cx| {
            window.dispatch_keystroke(keystroke, cx);
        })
        .expect("the window is open");
    shot.cx.run_until_parked();
}
