use ardia_state::TabId;
use ardia_state::model::PageEngine;
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::Popover;
use gpui::TestAppContext;

use super::support::send_and_park as send;
use crate::mock::HostCall;
use crate::msg::{MenuTarget, Msg};
use crate::popovers::context_menu::MenuEntry;
use crate::sidebar::row_look::{engine_mark_box, engine_mark_plate};
use crate::site::SiteMsg;
use crate::site::menus::{SiteMenu, engine_menu};
use crate::tests::support::Browser;

fn rules(browser: &Browser, cx: &mut TestAppContext, site: &str, engine: &str) {
    browser.patch(
        cx,
        SettingsPatch::new().set("websiteEngines", serde_json::json!({ site: engine })),
    );
}

fn engine_choices(browser: &Browser, cx: &mut TestAppContext, tab: &TabId) -> Vec<(String, bool)> {
    browser.view(cx, |view| {
        let state = view.host.store().snapshot();
        engine_menu(&state, state.tab(tab.as_str()).expect("tab"))
            .into_iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item(item) => Some((item.title.to_string(), item.checked)),
                _ => None,
            })
            .collect()
    })
}

fn webkit_browser(cx: &mut TestAppContext) -> Browser {
    Browser::open_with(cx, |host| host.set_webkit(true, false, false))
}

#[gpui::test]
fn engine_mark_shows_only_where_the_engine_differs(cx: &mut TestAppContext) {
    assert_eq!(engine_mark_box(16.0), 10.0);
    assert_ne!(engine_mark_plate(true), engine_mark_plate(false));
    let browser = webkit_browser(cx);
    let tab = browser.new_tab(cx, "https://app.example/inbox");
    browser.redraw(cx);
    assert!(browser.bounds(cx, "engine-mark:safari").is_none());
    rules(&browser, cx, "https://app.example", "webkit");
    browser.redraw(cx);
    assert!(browser.bounds(cx, "engine-mark:safari").is_some());
    let _ = tab;
    let plain = Browser::open(cx);
    let other = plain.new_tab(cx, "https://app.example/inbox");
    rules(&plain, cx, "https://app.example", "webkit");
    plain.redraw(cx);
    assert!(plain.bounds(cx, "engine-mark:safari").is_none());
    let _ = other;
}

#[gpui::test]
fn site_controls_offer_the_engine_choice(cx: &mut TestAppContext) {
    let browser = webkit_browser(cx);
    let tab = browser.new_tab(cx, "https://news.example/story");
    send(&browser, cx, Msg::TogglePopover(Popover::SiteControls));
    assert!(browser.bounds(cx, "site-engine").is_some());
    browser.click(cx, "site-engine");
    let menu = browser.view(cx, |view| view.ui.menu.clone());
    assert!(matches!(
        menu,
        Some((MenuTarget::Site(SiteMenu::Engine(ref known)), _)) if *known == tab
    ));
    let entries = engine_choices(&browser, cx, &tab);
    assert_eq!(
        entries,
        vec![
            ("Default (Chromium)".to_owned(), true),
            ("Chromium".to_owned(), false),
            (ardia_state::engines::second_engine_name().to_owned(), false)
        ]
    );
    send(
        &browser,
        cx,
        Msg::Site(SiteMsg::OpenIn(tab.clone(), Some(PageEngine::Webkit))),
    );
    send(&browser, cx, Msg::Site(SiteMsg::OpenIn(tab.clone(), None)));
    let calls = browser.host.calls();
    assert!(calls.contains(&HostCall::PageEngine(
        crate::host::PageEngineCommand::OpenIn {
            tab: tab.clone(),
            engine: PageEngine::Webkit,
        }
    )));
    assert!(calls.contains(&HostCall::PageEngine(
        crate::host::PageEngineCommand::Reset(tab.clone())
    )));
    send(&browser, cx, Msg::TogglePopover(Popover::SiteControls));
    send(&browser, cx, Msg::TogglePopover(Popover::SiteControls));
    let more = browser.pick_from_menu(cx, "site-more", Some("site-other-engine"));
    assert!(more.iter().any(|item| item.id == "site-other-engine"));
    assert!(browser.host.calls().contains(&HostCall::PageEngine(
        crate::host::PageEngineCommand::Toggle(tab.clone())
    )));
}

#[gpui::test]
fn streaming_sites_say_recommended_and_webkit_hides_site_settings(cx: &mut TestAppContext) {
    let browser = webkit_browser(cx);
    let tab = browser.new_tab(cx, "https://www.netflix.com/browse");
    let titles = engine_choices(&browser, cx, &tab);
    assert_eq!(
        titles[0],
        (
            format!(
                "Recommended ({})",
                ardia_state::engines::second_engine_name()
            ),
            true
        )
    );
    send(&browser, cx, Msg::TogglePopover(Popover::SiteControls));
    let more = browser.pick_from_menu(cx, "site-more", None);
    assert!(!more.iter().any(|item| item.id == "site-settings"));
    assert!(more.iter().any(|item| item.id == "site-other-engine"));
}

#[gpui::test]
fn site_controls_reset_to_the_parent_rule_before_the_streaming_list(cx: &mut TestAppContext) {
    let browser = webkit_browser(cx);
    let tab = browser.new_tab(cx, "https://www.netflix.com/browse");
    rules(&browser, cx, "https://netflix.com", "chromium");
    assert_eq!(
        engine_choices(&browser, cx, &tab)[0],
        ("Default (Chromium)".to_owned(), true)
    );
    browser.patch(
        cx,
        SettingsPatch::new().set(
            "websiteEngines",
            serde_json::json!({
                "https://netflix.com": "chromium",
                "https://www.netflix.com": "webkit",
            }),
        ),
    );
    let titles = engine_choices(&browser, cx, &tab);
    assert_eq!(titles[0], ("Default (Chromium)".to_owned(), false));
    assert_eq!(
        titles[2],
        (ardia_state::engines::second_engine_name().to_owned(), true)
    );
}

#[gpui::test]
fn no_engine_rows_without_webkit(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.new_tab(cx, "https://news.example/story");
    send(&browser, cx, Msg::TogglePopover(Popover::SiteControls));
    assert!(browser.bounds(cx, "site-engine").is_none());
    let more = browser.pick_from_menu(cx, "site-more", None);
    assert!(!more.iter().any(|item| item.id == "site-other-engine"));
    assert!(more.iter().any(|item| item.id == "site-settings"));
}

#[gpui::test]
fn searching_a_selection_uses_the_engine_of_the_tab_it_is_in(cx: &mut gpui::TestAppContext) {
    let browser = super::support::Browser::open(cx);
    browser.act(
        cx,
        ardia_state::Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        },
    );
    let work = browser
        .state()
        .profiles
        .values()
        .find(|p| p.name == "Work")
        .map(|p| p.id.clone())
        .expect("the Work profile");
    browser.patch(
        cx,
        ardia_state::settings::SettingsPatch::new().set(
            "extensionSearchEngines",
            serde_json::json!([{
                "profile": work.as_str(), "extensionId": "aaa", "extensionName": "Finder",
                "name": "Finder", "keyword": "find", "url": "https://find.example/?q=%s",
                "isDefault": true,
            }]),
        ),
    );
    browser.act(
        cx,
        ardia_state::Action::NewTab {
            window: browser.window.clone(),
            tab: ardia_state::NewTab {
                url: Some("https://work.example/".into()),
                profile: Some(work.clone()),
                background: true,
                ..Default::default()
            },
        },
    );
    let tab = browser
        .state()
        .tabs
        .values()
        .find(|t| t.profile_id == work)
        .map(|t| t.id.clone())
        .expect("a Work tab");
    assert_ne!(
        browser
            .state()
            .window(browser.window.as_str())
            .unwrap()
            .profile_id,
        work
    );

    browser.update(cx, |view, window, cx| {
        view.site_msg(
            crate::site::SiteMsg::Answer(
                tab,
                crate::site::SiteAnswer::SearchSelection {
                    text: "rust book".into(),
                    platform: false,
                    shift: false,
                    alt: false,
                },
            ),
            window,
            cx,
        );
    });
    cx.run_until_parked();

    assert!(
        browser
            .state()
            .tabs
            .values()
            .any(|t| t.url.starts_with("https://find.example/?q=rust"))
    );
}
