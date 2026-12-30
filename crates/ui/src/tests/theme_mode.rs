use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Bounds, Hsla, Modifiers, MouseButton, Pixels, Quad, TestAppContext, VisualTestContext,
    WindowHandle, point, px,
};
use state::actions::ProfilePatch;
use state::settings::SettingsPatch;
use state::windows::WindowKind;
use state::{Action, ProfileId};

use super::support::{Browser, FRAME, InWindow, MacGlass, OpenWindow, SteppedClock, tab_selector};
use crate::mock::MockUiHost;
use crate::settings::SettingsWindowView;
use crate::{UiHost, bind_global_keybindings, open_settings_window};

fn reported_theme(mode: &str, [r, g, b]: [f64; 3]) -> Arc<theme::ProfileTheme> {
    let color = serde_json::json!({"a": 1, "r": r, "g": g, "b": b});
    Arc::new(
        serde_json::from_value(serde_json::json!({
            "angle": 135, "grain": 0, "intensity": 1, "mode": mode, "texture": "grain", "translucency": 0,
            "stops": [
                {"color": color, "x": 0.3, "y": 0.3},
                {"color": color, "x": 0.7, "y": 0.7}
            ]
        }))
        .expect("a profile theme"),
    )
}

fn seed(host: &MockUiHost, appearance: &str, mode: &str) {
    seed_color(host, appearance, mode, [0.239, 0.741, 0.471]);
}

fn seed_color(host: &MockUiHost, appearance: &str, mode: &str, color: [f64; 3]) {
    host.dispatch(Action::UpdateSettings {
        patch: SettingsPatch::new()
            .set("appearance", appearance)
            .set("interfaceStyle", "classic")
            .set("spacesFollowAppearance", false),
        from_sync: false,
    });
    let profiles: Vec<ProfileId> = host.store().snapshot().profile_order.to_vec();
    for profile in profiles {
        host.dispatch(Action::UpdateProfile {
            profile,
            patch: ProfilePatch {
                theme: Some(Some(reported_theme(mode, color))),
                ..Default::default()
            },
        });
    }
}

fn settle(browser: &Browser, cx: &mut TestAppContext) {
    for _ in 0..30 {
        cx.executor().advance_clock(FRAME);
        cx.run_until_parked();
        browser.redraw(cx);
    }
}

fn painted_fill(browser: &Browser, cx: &mut TestAppContext, selector: &'static str) -> Hsla {
    let bounds: Bounds<Pixels> = browser
        .bounds(cx, selector)
        .unwrap_or_else(|| panic!("{selector} is laid out"));
    let visual = browser.visual(cx);
    visual.run_until_parked();
    let (quads, scale): (Vec<Quad>, f32) = browser.update(cx, |_, window, _| {
        (window.painted_quads(), window.scale_factor())
    });
    let near = |a: gpui::ScaledPixels, b: Pixels| (a.0 / scale - f32::from(b)).abs() < 0.75;
    quads
        .iter()
        .find(|quad| {
            near(quad.bounds.origin.x, bounds.origin.x)
                && near(quad.bounds.origin.y, bounds.origin.y)
                && near(quad.bounds.size.width, bounds.size.width)
                && (quad.bounds.size.height.0 / scale - f32::from(bounds.size.height)).abs() <= 1.5
                && quad.background.as_solid().is_some_and(|fill| fill.a > 0.5)
        })
        .and_then(|quad| quad.background.as_solid())
        .unwrap_or_else(|| {
            let inside: Vec<_> = quads
                .iter()
                .filter(|quad| {
                    near(quad.bounds.origin.x, bounds.origin.x)
                        || near(quad.bounds.origin.y, bounds.origin.y)
                })
                .map(|quad| (quad.bounds, quad.background.as_solid()))
                .collect();
            panic!("{selector} at {bounds:?} paints a fill; quads on its edges: {inside:?}")
        })
}

fn settings_window(
    cx: &mut TestAppContext,
    appearance: &str,
    mode: &str,
) -> WindowHandle<SettingsWindowView> {
    cx.update(bind_global_keybindings);
    let host = MockUiHost::fresh();
    host.open_window(WindowKind::Main, Some("https://example.com"))
        .expect("a main window");
    seed(&host, appearance, mode);
    let shared: Arc<dyn UiHost> = host;
    let handle = cx
        .update(|cx| open_settings_window(shared, cx))
        .expect("settings open")
        .downcast::<SettingsWindowView>()
        .expect("a settings window");
    cx.run_until_parked();
    handle
}

#[gpui::test]
fn a_bright_dark_mode_theme_keeps_the_new_tab_bar_dark(cx: &mut TestAppContext) {
    let browser = Browser::open_with(cx, |host| seed(host, "dark", "dark"));
    browser.redraw(cx);
    browser.keys(cx, "cmd-t");
    settle(&browser, cx);
    assert!(
        browser.view(cx, |view| view.panel.is_open()),
        "command T opens the new tab bar"
    );
    let bar = painted_fill(&browser, cx, "ntp-bar");
    assert!(
        bar.l < 0.3,
        "the new tab bar paints in the dark theme the profile asks for, as 0.2.49 does: {bar:?}"
    );
    let (window_text, window_dark) =
        browser.view(cx, |view| (view.look().p.text, view.look().dark));
    assert!(window_dark, "the window keeps the dark appearance");
    assert!(
        window_text.l > 0.9,
        "card and bar text stays light on dark: {window_text:?}"
    );
}

#[gpui::test]
fn settings_follow_the_app_appearance_whatever_the_profile_theme(cx: &mut TestAppContext) {
    for (mode, label) in [
        ("dark", "a dark mode theme"),
        ("light", "a light mode theme"),
    ] {
        let handle = settings_window(cx, "dark", mode);
        let (dark, text) = handle.read_view(cx, |view, _| (view.look.dark, view.look.p.text));
        assert!(
            dark && text.l > 0.9,
            "{label}: Settings stays dark with the app set to dark, as 0.2.49's utility look does: dark {dark}, text {text:?}"
        );
        handle.with_view(cx, |_, window, _| window.remove_window());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn delete_profile_wraps_inside_the_settings_palette_and_keeps_both_actions_visible(
    cx: &mut TestAppContext,
) {
    cx.update(crate::alert::install_prompt_builder);
    for (appearance, profile) in [("dark", "light"), ("light", "dark")] {
        let handle = settings_window(cx, appearance, profile);
        let question = crate::settings::delete_profile_question(
            &"W".repeat(600),
            crate::settings::DeletedData::OnlyContainers,
        );
        let (panel, mut answer) = handle
            .update(cx, |view, window, cx| {
                (
                    view.look.p.theme_panel,
                    crate::prompt_confirmation(window, cx, &question),
                )
            })
            .expect("settings open");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.run_until_parked();
        let title = visual.debug_bounds("prompt-title").expect("title");
        let warning = visual.debug_bounds("prompt-detail").expect("warning");
        let cancel = visual.debug_bounds("prompt-action-1").expect("cancel");
        let delete = visual.debug_bounds("prompt-action-0").expect("delete");
        assert!(title.size.height > gpui::px(30.) && title.bottom() < warning.top());
        assert!(warning.size.height > gpui::px(20.) && warning.bottom() < delete.top());
        for text in [title, warning] {
            assert!(text.left() >= cancel.left() && text.right() <= delete.right());
        }
        assert!(cancel.right() < delete.left() && cancel.top() == delete.top());
        visual.update(|window, _| {
            assert!(delete.bottom() < window.viewport_size().height);
            assert!(window.painted_quads().iter().any(|quad| {
                let width = quad.bounds.size.width.0 / window.scale_factor();
                quad.background.as_solid() == Some(panel)
                    && width > f32::from(warning.size.width)
                    && width < f32::from(window.viewport_size().width)
            }));
        });
        assert_eq!(answer.try_recv(), Ok(None));
        visual.simulate_click(delete.center(), Modifiers::none());
        visual.run_until_parked();
        assert_eq!(answer.try_recv(), Ok(Some(true)));
        handle.with_view(cx, |_, window, _| window.remove_window());
    }
}

#[gpui::test]
fn renaming_a_sidebar_row_types_in_the_sidebar_ink(cx: &mut TestAppContext) {
    let browser = Browser::open_with(cx, |host| seed(host, "dark", "dark"));
    let tab = browser.new_tab(cx, "https://example.org/");
    let selector: &'static str = Box::leak(format!("tab-row:{}", tab.as_str()).into_boxed_str());
    let row = browser.drawn(cx, selector);
    let mut visual = browser.visual(cx);
    visual.simulate_click(row.center(), Modifiers::none());
    visual.simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: row.center(),
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    visual.run_until_parked();
    let (typed, label) = browser.handle.read_view(cx, |view, app| {
        (
            view.rename_input.read(app).style().text,
            view.look().ink().p.text,
        )
    });
    assert_eq!(
        typed, label,
        "the name being edited uses the row's dark ink on the bright green, not the window's light text"
    );
}

fn painted_text_colors(
    browser: &Browser,
    cx: &mut TestAppContext,
    selector: &'static str,
) -> Vec<Hsla> {
    let bounds: Bounds<Pixels> = browser
        .bounds(cx, selector)
        .unwrap_or_else(|| panic!("{selector} is laid out"));
    let _ = crate::primitives::fade_label::take_painted_labels();
    cx.in_window(browser.handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    crate::primitives::fade_label::take_painted_labels()
        .into_iter()
        .filter(|(label_bounds, _)| label_bounds.intersects(&bounds))
        .map(|(_, color)| color)
        .collect()
}

fn hover_browser(cx: &mut TestAppContext, layout: &str, style: &str) -> Browser {
    use crate::sidebar::hover_card::text_probe::UnderlineCardText;
    cx.set_global(UnderlineCardText);
    let browser = Browser::open_with(cx, |host| {
        seed_color(host, "light", "light", [0.38, 0.40, 0.42]);
    });
    browser.visual(cx).composite_mac_glass(true);
    crate::look::note_liquid_glass_available(true);
    browser.patch(
        cx,
        SettingsPatch::new()
            .set("interfaceStyle", style)
            .set("adaptTextToColor", true)
            .set("tabLayout", layout),
    );
    browser.view(cx, |view| {
        let look = view.look();
        assert_eq!(look.glass, style == "glass");
        assert!(look.ink().p.text.l > 0.5 && look.p.text.l < 0.5);
    });
    browser
}

fn hover_text(
    browser: &Browser,
    cx: &mut TestAppContext,
    target: &'static str,
    card: &'static str,
) -> (Vec<Hsla>, Vec<Hsla>) {
    browser.settle_rows(cx);
    browser.settle_strip(cx);
    let center = browser.drawn(cx, target).center();
    let mut visual = browser.visual(cx);
    for dx in [0., 2.] {
        visual.simulate_mouse_move(center + point(px(dx), px(0.)), None, Modifiers::none());
        visual.run_until_parked();
    }
    visual.executor().advance_clock(Duration::from_secs(1));
    visual.run_until_parked();
    crate::sidebar::motion_clock::advance(Duration::from_millis(theme::motion::HOVER_CARD_FADE_MS));
    let titles = painted_text_colors(browser, cx, card);
    let colors = browser.update(cx, |_, window, _| {
        let scale = window.scale_factor();
        let bounds = window.debug_bounds(card).expect("hover card").scale(scale);
        let lines: Vec<_> = window
            .painted_underlines()
            .into_iter()
            .filter(|line| bounds.contains(&line.bounds.center()))
            .collect();
        let pin = window
            .debug_bounds("hover-card-pin")
            .map(|pin| pin.scale(scale));
        if card != "live-hover-card" {
            use crate::sidebar::hover_card::{HEADER, PAD};
            let header_end = bounds.top() + crate::scale::px(PAD + HEADER).scale(scale);
            assert!(
                lines.iter().any(|line| line.bounds.top() >= header_end
                    && pin.is_none_or(|tile| line.bounds.bottom() < tile.top())),
                "address"
            );
        }
        if card == "tab-hover-card" {
            let pin = pin.expect("pin tile");
            assert!(
                lines.iter().any(|line| pin.contains(&line.bounds.center())),
                "pin label"
            );
        }
        lines.into_iter().map(|line| line.color).collect()
    });
    (titles, colors)
}

#[gpui::test]
fn tab_hover_card_text_follows_the_card_backdrop(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    for (layout, target, card, style) in [
        ("sidebar", "tab-row", "tab-hover-card", "glass"),
        ("top", "strip-tab", "strip-hover-card", "glass"),
        ("sidebar", "tab-row", "tab-hover-card", "classic"),
        ("top", "strip-tab", "strip-hover-card", "classic"),
    ] {
        let browser = hover_browser(cx, layout, style);
        let tab = browser.active();
        browser.new_tab(cx, "https://example.org/");
        let (titles, colors) = hover_text(&browser, cx, tab_selector(target, &tab), card);
        let readable = |color: &Hsla| (color.l < 0.5) == (style == "glass");
        assert!(
            !titles.is_empty() && titles.iter().all(readable),
            "{card} title on {style} painted {titles:?}"
        );
        assert!(
            colors.iter().all(readable),
            "{card} address and actions on {style} painted {colors:?}"
        );
        browser.remove_window(cx);
    }
}

#[gpui::test]
fn live_hover_card_text_follows_the_card_backdrop(cx: &mut TestAppContext) {
    use state::live::{LiveFolderKind, LiveSourceId, LiveState, documents};
    let _clock = SteppedClock::start();
    for style in ["glass", "classic"] {
        let browser = hover_browser(cx, "sidebar", style);
        let mut live = LiveState::default();
        let folder = live.create_folder(
            "lf".into(),
            browser.profile().as_str(),
            LiveFolderKind::Documents,
            Some(vec![LiveSourceId::Gdrive]),
            0,
        );
        let items = documents::map_drive(&serde_json::json!({"files": [{
            "id": "1", "name": "Plan", "webViewLink": "https://docs.google.com/document/d/1",
            "modifiedTime": "2026-01-01T00:00:00Z", "lastModifyingUser": {"displayName": "Mira"}
        }]}));
        live.apply_fetch(
            &folder,
            items,
            &Default::default(),
            1,
            &Default::default(),
            &Default::default(),
        );
        browser.host.sync_live(live);
        browser.redraw(cx);
        let (_, colors) = hover_text(&browser, cx, "live-item-row", "live-hover-card");
        assert!(
            colors.len() >= 3
                && colors
                    .iter()
                    .all(|color| (color.l < 0.5) == (style == "glass")),
            "live title, metadata and editor on {style} painted {colors:?}"
        );
        browser.remove_window(cx);
    }
}

#[gpui::test]
fn cached_sidebar_rows_paint_with_the_sidebar_ink(cx: &mut TestAppContext) {
    let browser = Browser::open_with(cx, |host| seed(host, "dark", "dark"));
    let first = browser.active();
    let second = browser.new_tab(cx, "https://two.example");
    browser.create_group(cx, vec![first, second], "Folder");
    let inactive = browser.new_tab(cx, "");
    let active = browser.new_tab(cx, "");
    settle(&browser, cx);

    let inactive: &'static str =
        Box::leak(format!("tab-row:{}", inactive.as_str()).into_boxed_str());
    let active: &'static str = Box::leak(format!("tab-row:{}", active.as_str()).into_boxed_str());
    for selector in ["folder-title", inactive, active] {
        let colors: Vec<_> = painted_text_colors(&browser, cx, selector)
            .into_iter()
            .filter(|color| color.a > 0.)
            .collect();
        assert!(
            !colors.is_empty() && colors.iter().all(|color| color.l < 0.1),
            "{selector} paints with the dark sidebar ink: {colors:?}"
        );
    }
}

#[gpui::test]
fn an_active_strip_chip_and_split_chip_keep_readable_titles_on_a_bright_dark_theme(
    cx: &mut TestAppContext,
) {
    let _clock = super::support::SteppedClock::start();
    let browser = Browser::open_with(cx, |host| {
        seed(host, "dark", "dark");
        host.dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new().set("tabLayout", "top"),
            from_sync: false,
        });
    });
    let first = browser.new_tab(cx, "https://example.org/");
    browser.settle_strip(cx);
    let chip_selector: &'static str =
        Box::leak(format!("strip-title:{}", first.as_str()).into_boxed_str());
    let chip_colors = painted_text_colors(&browser, cx, chip_selector);
    assert!(
        !chip_colors.is_empty() && chip_colors.iter().all(|c| c.l > 0.9),
        "active strip chip title stays light on the dark card: {chip_colors:?}"
    );
    let second = browser.new_tab(cx, "https://example.net/");
    browser.split_tabs(
        cx,
        vec![first.clone(), second],
        state::model::Orientation::Horizontal,
    );
    browser.activate_tab(cx, &first);
    browser.settle_split_motion(cx);
    browser.settle_strip(cx);
    let split_selector: &'static str =
        Box::leak(format!("strip-split-title:{}", first.as_str()).into_boxed_str());
    let split_colors = painted_text_colors(&browser, cx, split_selector);
    assert!(
        !split_colors.is_empty() && split_colors.iter().all(|c| c.l > 0.9),
        "active split chip title stays light on the dark card: {split_colors:?}"
    );
}

#[gpui::test]
fn incognito_light_visual_effect_popovers_use_dark_appearance(cx: &mut TestAppContext) {
    cx.update(bind_global_keybindings);
    let host = MockUiHost::fresh();
    host.dispatch(Action::UpdateSettings {
        patch: SettingsPatch::new()
            .set("appearance", "light")
            .set("interfaceStyle", "classic"),
        from_sync: false,
    });
    let incognito = host
        .open_window(WindowKind::Incognito, Some("https://private.example/page"))
        .expect("incognito window");
    let shared: Arc<dyn UiHost> = host;
    let handle = cx
        .update(|cx| {
            crate::open_browser_window(
                shared,
                crate::OpenWindowTarget {
                    window_id: incognito,
                    ..crate::OpenWindowTarget::default()
                },
                cx,
            )
        })
        .expect("incognito opens")
        .downcast::<crate::BrowserWindowView>()
        .expect("browser view");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.set_composites_visual_effects(true);
    cx.in_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    handle.with_view(cx, |view, window, cx| {
        view.handle(
            crate::msg::Msg::TogglePopover(state::windows::Popover::SiteControls),
            window,
            cx,
        );
    });
    for _ in 0..20 {
        cx.executor().advance_clock(FRAME);
        cx.run_until_parked();
        cx.in_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
    let (dark, surface_dark, regions) = handle
        .read_with(cx, |view, _| (view.look().dark, view.look().p.surface_dark))
        .map(|(dark, surface_dark)| {
            let regions = cx.in_window(handle.into(), |_, window, _| {
                window
                    .rendered_scene()
                    .visual_effect_regions
                    .iter()
                    .map(|region| region.appearance)
                    .collect::<Vec<_>>()
            });
            (dark, surface_dark, regions)
        })
        .expect("open");
    assert!(dark && surface_dark, "incognito stays dark in Light mode");
    assert!(
        !regions.is_empty()
            && regions
                .iter()
                .all(|appearance| *appearance == gpui::BackdropAppearance::Dark),
        "incognito popovers pin their NSVisualEffectView appearance to dark in Light mode: {regions:?}"
    );
}

#[gpui::test]
fn settings_opened_from_incognito_light_stays_light_and_confirms_without_main_window(
    cx: &mut TestAppContext,
) {
    cx.update(bind_global_keybindings);
    let host = MockUiHost::fresh();
    host.dispatch(Action::CreateProfile {
        name: "Work".into(),
        color: None,
        icon: None,
    });
    host.dispatch(Action::UpdateSettings {
        patch: SettingsPatch::new()
            .set("appearance", "light")
            .set("interfaceStyle", "classic"),
        from_sync: false,
    });
    let incognito = host
        .open_window(WindowKind::Incognito, Some("https://private.example/"))
        .expect("incognito window");
    host.dispatch(Action::FocusWindow { window: incognito });
    let shared: Arc<dyn UiHost> = host.clone();
    let handle = cx
        .update(|cx| open_settings_window(shared, cx))
        .expect("settings open")
        .downcast::<SettingsWindowView>()
        .expect("settings view");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.set_composites_visual_effects(true);
    let appearance_pane = crate::settings::rows::Pane::ALL
        .iter()
        .position(|pane| *pane == crate::settings::rows::Pane::Appearance)
        .expect("appearance pane");
    handle.with_view(cx, |view, window, cx| {
        view.handle(crate::msg::Msg::SettingsPane(appearance_pane), window, cx);
        view.handle(
            crate::msg::Msg::Command("settings:interfaceSizeMenu".into()),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    cx.in_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let (dark, surface_dark, text, backdrop_appearance, search_text) =
        handle.read_view(cx, |view, app| {
            (
                view.look.dark,
                view.look.p.surface_dark,
                view.look.p.text,
                view.look.backdrop(true).appearance,
                view.search.read(app).style().text,
            )
        });
    let popover_appearances = cx.in_window(handle.into(), |_, window, _| {
        window
            .rendered_scene()
            .visual_effect_regions
            .iter()
            .map(|region| region.appearance)
            .collect::<Vec<_>>()
    });
    assert!(
        !dark && !surface_dark && text.l < 0.2 && search_text.l < 0.2,
        "Settings stays light when opened from an Incognito-only Light session: dark={dark} surface_dark={surface_dark} text={text:?} search={search_text:?}"
    );
    assert_eq!(backdrop_appearance, gpui::BackdropAppearance::Light);
    assert!(
        !popover_appearances.is_empty()
            && popover_appearances
                .iter()
                .all(|appearance| *appearance == gpui::BackdropAppearance::Light),
        "Settings popovers pin their NSVisualEffectView appearance to light: {popover_appearances:?}"
    );
    use crate::settings::DeletedData;
    for (profile, shares, deleted) in [
        ("default", false, DeletedData::Nothing),
        ("work", false, DeletedData::Everything),
        ("work", true, DeletedData::OnlyContainers),
    ] {
        if shares {
            let work = host.store().snapshot().profile_order[1].clone();
            host.dispatch(Action::CreateContainer {
                profile: work.clone(),
                name: "Bank".into(),
                color: Default::default(),
                icon: None,
            });
            host.dispatch(Action::ShareProfileData {
                profile: work,
                with: state::ProfileId::default_profile(),
            });
            cx.run_until_parked();
        }
        let questions = || -> Vec<_> {
            let calls = host.calls().into_iter();
            calls
                .filter_map(|call| match call {
                    crate::mock::HostCall::Confirm { question, .. } => Some(question.message),
                    _ => None,
                })
                .collect()
        };
        let before = questions().len();
        handle.with_view(cx, |view, window, cx| {
            view.profile = view
                .state
                .profiles
                .values()
                .find(|p| (p.id.as_str() == "default") == (profile == "default"))
                .map(|p| p.id.clone());
            view.handle(
                crate::msg::Msg::Command("settings:deleteProfile".into()),
                window,
                cx,
            );
        });
        cx.run_until_parked();
        assert_eq!(
            questions()[before..],
            [crate::settings::delete_profile_question("", deleted).message],
            "Settings asks about {profile} even when only an Incognito window is open"
        );
    }
}

#[gpui::test]
fn settings_and_people_inputs_restyle_when_appearance_changes(cx: &mut TestAppContext) {
    cx.update(bind_global_keybindings);
    let host = MockUiHost::fresh();
    host.dispatch(Action::UpdateSettings {
        patch: SettingsPatch::new()
            .set("appearance", "light")
            .set("interfaceStyle", "classic"),
        from_sync: false,
    });
    let shared: Arc<dyn UiHost> = host.clone();
    let handle = cx
        .update(|cx| open_settings_window(shared, cx))
        .expect("settings open")
        .downcast::<SettingsWindowView>()
        .expect("settings view");
    handle.with_view(cx, |view, window, cx| {
        view.handle(
            crate::msg::Msg::People(crate::profiles::layer::PeopleMsg::CreateProfile),
            window,
            cx,
        );
    });
    let read_colors = |cx: &mut TestAppContext| {
        cx.in_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        handle.read_view(cx, |view, app| {
            (
                view.search.read(app).style().text,
                view.automations.fields.test_link.read(app).style().text,
                view.extras.setup_input.read(app).style().text,
                view.people
                    .read(app)
                    .active_input()
                    .expect("create input")
                    .read(app)
                    .style()
                    .text,
            )
        })
    };
    let light = read_colors(cx);
    assert!(
        light.0.l < 0.2 && light.1.l < 0.2 && light.2.l < 0.2 && light.3.l < 0.2,
        "Light appearance uses dark input text: {light:?}"
    );
    host.dispatch(Action::UpdateSettings {
        patch: SettingsPatch::new().set("appearance", "dark"),
        from_sync: false,
    });
    cx.run_until_parked();
    let dark = read_colors(cx);
    assert!(
        dark.0.l > 0.85 && dark.1.l > 0.85 && dark.2.l > 0.85 && dark.3.l > 0.85,
        "Dark appearance restyles all Settings and People inputs to light text: {dark:?}"
    );
    host.dispatch(Action::UpdateSettings {
        patch: SettingsPatch::new().set("appearance", "light"),
        from_sync: false,
    });
    cx.run_until_parked();
    let light_again = read_colors(cx);
    assert!(
        light_again.0.l < 0.2
            && light_again.1.l < 0.2
            && light_again.2.l < 0.2
            && light_again.3.l < 0.2,
        "Returning to Light restores dark input text: {light_again:?}"
    );
}

#[gpui::test]
fn close_tabs_wraps_the_warning_in_the_browser_palette(cx: &mut TestAppContext) {
    cx.update(crate::alert::install_prompt_builder);
    for mode in ["dark", "light"] {
        let browser = Browser::open_with(cx, |host| seed(host, mode, mode));
        let (panel, mut answer) = browser
            .handle
            .update(cx, |view, window, cx| {
                let prompt = crate::host::confirmation_prompt(
                    false,
                    "This window has 27 tabs open in your Private Browsing profile.",
                    "Close All Tabs",
                    "Cancel",
                );
                (
                    view.look.p.theme_panel,
                    prompt.show(window, cx, "Close 27 tabs?"),
                )
            })
            .expect("browser open");
        let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
        visual.run_until_parked();
        let detail = visual.debug_bounds("prompt-detail").expect("warning");
        let cancel = visual.debug_bounds("prompt-action-1").expect("Cancel");
        let close = visual
            .debug_bounds("prompt-action-0")
            .expect("Close All Tabs");
        assert!(detail.size.height > gpui::px(20.) && detail.bottom() < close.top());
        assert!(detail.left() >= cancel.left() && detail.right() <= close.right());
        visual.update(|window, _| {
            assert!(window.painted_quads().iter().any(|quad| {
                let width = quad.bounds.size.width.0 / window.scale_factor();
                quad.background.as_solid() == Some(panel)
                    && width > f32::from(detail.size.width)
                    && width < f32::from(window.viewport_size().width)
            }));
        });
        visual.simulate_click(close.center(), Modifiers::none());
        visual.run_until_parked();
        assert_eq!(answer.try_recv(), Ok(Some(0)));
    }
}

#[gpui::test]
fn bright_saturated_custom_color_uses_dark_ink_for_window_controls_and_report_dialog(
    cx: &mut TestAppContext,
) {
    use crate::report::state::ReportView;
    use crate::window::caption_buttons;
    use state::shortcuts::Platform;

    let orange = [244.0 / 255.0, 118.0 / 255.0, 45.0 / 255.0];
    let browser = Browser::open_with(cx, |host| seed_color(host, "dark", "dark", orange));
    caption_buttons::draw_as(Some(Platform::Linux));
    caption_buttons::lay_out_as(Some(Some(gpui::WindowButtonLayout {
        left: [
            Some(gpui::WindowButton::Close),
            Some(gpui::WindowButton::Minimize),
            Some(gpui::WindowButton::Maximize),
        ],
        right: [None, None, None],
    })));
    browser.host.set_report(Some(ReportView {
        window: Some(browser.window.clone()),
        ..ReportView::default()
    }));
    browser.redraw(cx);

    let close_bounds = browser
        .bounds(cx, "caption-close")
        .expect("top-left close button laid out");
    let close_colors: Vec<Hsla> = browser.update(cx, |_, window, _| {
        let scale = window.scale_factor();
        let target = close_bounds.scale(scale);
        window
            .rendered_scene()
            .flatten_groups()
            .monochrome_sprites
            .iter()
            .filter(|sprite| sprite.bounds.intersects(&target) && sprite.color.a > 0.1)
            .map(|sprite| sprite.color)
            .collect()
    });
    let report_text = browser.handle.read_view(cx, |view, app| {
        view.report_sheet
            .as_ref()
            .expect("report sheet mounted")
            .read(app)
            .title_input_style(app)
            .text
    });
    let dialog_palette = cx.in_window(browser.handle.into(), |_, window, cx| {
        crate::alert::window_palette(window, cx)
    });
    caption_buttons::lay_out_as(None);
    caption_buttons::draw_as(None);

    assert!(
        !close_colors.is_empty() && close_colors.iter().all(|c| c.l < 0.2),
        "top-left window controls on #F4762D use dark ink, not low-contrast white: {close_colors:?}"
    );
    assert!(
        report_text.l < 0.2,
        "report dialog text on classic #F4762D sheet uses dark ink: {report_text:?}"
    );
    assert!(
        dialog_palette.text.l < 0.2,
        "window_palette on classic #F4762D sheet uses dark ink: {:?}",
        dialog_palette.text
    );

    browser.visual(cx).composite_mac_glass(true);
    crate::look::note_liquid_glass_available(true);
    browser.patch(cx, SettingsPatch::new().set("interfaceStyle", "glass"));
    browser.redraw(cx);
    let glass_report_text = browser.handle.read_view(cx, |view, app| {
        view.report_sheet
            .as_ref()
            .expect("report sheet mounted")
            .read(app)
            .title_input_style(app)
            .text
    });
    let glass_dialog_palette = cx.in_window(browser.handle.into(), |_, window, cx| {
        crate::alert::window_palette(window, cx)
    });
    assert!(
        glass_report_text.l > 0.8 && glass_dialog_palette.text.l > 0.8,
        "glass sheets keep light text on dark glass: report={glass_report_text:?} dialog={:?}",
        glass_dialog_palette.text
    );
    browser.remove_window(cx);

    for (appearance, want_light_ink) in [("dark", true), ("light", false)] {
        let preset = Browser::open_with(cx, |host| {
            host.dispatch(Action::UpdateSettings {
                patch: SettingsPatch::new()
                    .set("appearance", appearance)
                    .set("interfaceStyle", "classic"),
                from_sync: false,
            });
        });
        preset.host.set_report(Some(ReportView {
            window: Some(preset.window.clone()),
            ..ReportView::default()
        }));
        preset.redraw(cx);
        let text = preset.handle.read_view(cx, |view, app| {
            view.report_sheet
                .as_ref()
                .expect("report sheet mounted")
                .read(app)
                .title_input_style(app)
                .text
        });
        assert_eq!(
            text.l > 0.5,
            want_light_ink,
            "preset {appearance} report dialog text: {text:?}"
        );
        preset.remove_window(cx);
    }
}
