use std::sync::Arc;

use gpui::{Hsla, TestAppContext};
use state::actions::PageUpdate;
use state::settings::SettingsPatch;
use state::shortcuts::Platform;
use state::{Action, ProfilePatch};
use theme::RgbaColor;

use super::support::Browser;
use crate::window::caption_buttons::draw_as;

const READABLE: f32 = 3.0;
const WHITE: [f64; 3] = [1.0, 1.0, 1.0];
const GREEN: [f64; 3] = [0.337, 0.643, 0.439];
const AMBER: [f64; 3] = [0.706, 0.525, 0.251];
const BUTTONS: [&str; 4] = [
    "app-menu",
    "caption-minimize",
    "caption-maximize",
    "caption-close",
];

struct Drawn;

impl Drop for Drawn {
    fn drop(&mut self) {
        draw_as(None);
    }
}

fn paint_window(browser: &Browser, cx: &mut TestAppContext, painted: Option<(&str, [f64; 3])>) {
    let theme = painted.map(|(mode, [r, g, b])| {
        let color = serde_json::json!({"a": 1, "r": r, "g": g, "b": b});
        Arc::new(
            serde_json::from_value(serde_json::json!({
                "intensity": 1, "translucency": 0, "mode": mode,
                "stops": [{"color": color, "x": 0.3, "y": 0.3}, {"color": color, "x": 0.7, "y": 0.7}]
            }))
            .expect("a theme"),
        )
    });
    for profile in browser.state().profile_order.iter().cloned() {
        browser.act(
            cx,
            Action::UpdateProfile {
                profile,
                patch: ProfilePatch {
                    theme: Some(theme.clone()),
                    ..ProfilePatch::default()
                },
            },
        );
    }
}

fn extend(browser: &Browser, cx: &mut TestAppContext, site: Option<RgbaColor>) {
    browser.patch(
        cx,
        SettingsPatch::new().set("extendWebsiteColor", site.is_some()),
    );
    browser.update_page(
        cx,
        &browser.active(),
        PageUpdate {
            theme_color: Some(site),
            ..PageUpdate::default()
        },
    );
}

fn rgba(color: Hsla) -> RgbaColor {
    let color = color.to_rgb();
    RgbaColor::new(color.r, color.g, color.b, color.a)
}

fn painted_glyph(
    browser: &Browser,
    cx: &mut TestAppContext,
    selector: &'static str,
) -> Option<RgbaColor> {
    let button = browser.bounds(cx, selector)?;
    browser.update(cx, |_, window, _| {
        let scale = window.scale_factor();
        window
            .rendered_scene()
            .flatten_groups()
            .monochrome_sprites
            .iter()
            .find(|sprite| {
                let center = sprite.bounds.center();
                sprite.color.a > 0.05
                    && button.contains(&gpui::point(
                        gpui::px(center.x.0 / scale),
                        gpui::px(center.y.0 / scale),
                    ))
            })
            .map(|sprite| rgba(sprite.color))
    })
}

fn grounds_under(
    browser: &Browser,
    cx: &mut TestAppContext,
    selector: &'static str,
    site: Option<RgbaColor>,
) -> Vec<RgbaColor> {
    let at = browser.drawn(cx, selector).center();
    let (x, y) = (crate::scale::points(at.x), crate::scale::points(at.y));
    browser.view(cx, |view| {
        let layout = view.layout.as_ref().expect("a layout");
        let holds = |rect: crate::window::layout::Rect| {
            (rect.x..=rect.right()).contains(&x) && (rect.y..=rect.bottom()).contains(&y)
        };
        if holds(layout.card) {
            vec![site.unwrap_or_else(|| rgba(view.look.p.card))]
        } else {
            view.look.theme.window_tint.map(RgbaColor::opaque).to_vec()
        }
    })
}

fn show_sidebar(browser: &Browser, cx: &mut TestAppContext, shown: bool) {
    let hides = browser.view(cx, |view| {
        view.state.auto_hides_tabs(view.window_id.as_str())
    });
    if hides == shown {
        browser.toggle_sidebar(cx);
    }
    browser.update(cx, |view, _, _| {
        view.snap_dock(if shown { 1.0 } else { 0.0 })
    });
    browser.redraw(cx);
}

fn assert_buttons_read(
    cx: &mut TestAppContext,
    platform: Platform,
    layouts: &[(&str, &str, bool)],
    at_least: usize,
) {
    let _drawn = Drawn;
    draw_as(Some(platform));
    let browser = Browser::open(cx);
    let mut unreadable = Vec::new();
    let mut checked = 0;
    for &(tabs, address, sidebar) in layouts {
        browser.patch(
            cx,
            SettingsPatch::new()
                .set("tabLayout", tabs)
                .set("addressBar", address)
                .set("interfaceStyle", "classic")
                .set("spacesFollowAppearance", false),
        );
        show_sidebar(&browser, cx, sidebar);
        for appearance in ["light", "dark"] {
            browser.patch(cx, SettingsPatch::new().set("appearance", appearance));
            for window in [
                None,
                Some(("auto", WHITE)),
                Some(("dark", GREEN)),
                Some(("dark", AMBER)),
            ] {
                paint_window(&browser, cx, window);
                for site in [None, Some(RgbaColor::WHITE), Some(RgbaColor::hex(0x0D1117))] {
                    extend(&browser, cx, site);
                    browser.redraw(cx);
                    for button in BUTTONS {
                        let Some(ink) = painted_glyph(&browser, cx, button) else {
                            continue;
                        };
                        checked += 1;
                        let worst = grounds_under(&browser, cx, button, site)
                            .into_iter()
                            .map(|ground| ink.over(ground).contrast_ratio(ground))
                            .fold(f32::INFINITY, f32::min);
                        if worst < READABLE {
                            let site = site.map(|site| site.r);
                            unreadable.push(format!(
                                "{tabs} tabs, address in {address}, sidebar {sidebar}, {appearance}, window {window:?}, site {site:?}: {button} {worst:.2}:1"
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(checked >= at_least, "only {checked} buttons were drawn");
    assert!(
        unreadable.is_empty(),
        "{} of {checked} buttons can't be read:\n{}",
        unreadable.len(),
        unreadable.join("\n")
    );
}

const TOP_TABS: [(&str, &str, bool); 1] = [("top", "toolbar", true)];
const SIDEBARS: [(&str, &str, bool); 2] =
    [("sidebar", "toolbar", true), ("sidebar", "sidebar", true)];
const HIDDEN_SIDEBAR: [(&str, &str, bool); 1] = [("sidebar", "toolbar", false)];

#[gpui::test]
fn linux_buttons_read_on_the_tab_strip(cx: &mut TestAppContext) {
    assert_buttons_read(cx, Platform::Linux, &TOP_TABS, 96);
}

#[gpui::test]
fn linux_buttons_read_beside_the_sidebar(cx: &mut TestAppContext) {
    assert_buttons_read(cx, Platform::Linux, &SIDEBARS, 192);
}

#[gpui::test]
fn linux_buttons_read_on_the_toolbar_with_the_sidebar_hidden(cx: &mut TestAppContext) {
    assert_buttons_read(cx, Platform::Linux, &HIDDEN_SIDEBAR, 96);
}

#[gpui::test]
fn windows_buttons_read_on_the_tab_strip(cx: &mut TestAppContext) {
    assert_buttons_read(cx, Platform::Windows, &TOP_TABS, 96);
}

#[gpui::test]
fn windows_buttons_read_beside_the_sidebar(cx: &mut TestAppContext) {
    assert_buttons_read(cx, Platform::Windows, &SIDEBARS, 192);
}

#[gpui::test]
fn windows_buttons_read_on_the_toolbar_with_the_sidebar_hidden(cx: &mut TestAppContext) {
    assert_buttons_read(cx, Platform::Windows, &HIDDEN_SIDEBAR, 72);
}
