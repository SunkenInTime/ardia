use ardia_engine::{
    Adoption, BrowserEngine, EngineEvent, EngineProfileId, EngineTabId, EngineWindowId,
    NewBrowserKind, OpenTab, Rect,
};
use ardia_state::WindowId;
use ardia_state::model::Frame;
use ardia_state::windows::WindowKind;
use ardia_ui::{HostCommand, UiHost};

use crate::common::Harness;

fn engine_made_window(h: &Harness, profile: EngineProfileId) -> (EngineWindowId, WindowId) {
    let made = h
        .engine
        .simulate_new_browser(Some(profile), NewBrowserKind::Normal)
        .expect("the policy gives a new normal browser a window");
    h.pump();
    let window = h
        .state()
        .window_order
        .iter()
        .find(|id| h.app.engine_window(id) == Some(made))
        .cloned()
        .expect("Ardia adopts the engine's window");
    (made, window)
}

#[test]
fn a_window_opens_at_the_frame_the_engine_was_asked_for() {
    let h = Harness::new("engine-made-frame");
    let opener = h.live(&h.open(&h.window(), "https://opener.example/"));
    let profile = h.engine.tab_info(opener).unwrap().profile;
    let partly_off_screen = Rect::new(-100.0, 210.0, 900.0, 700.0);
    for asked in [Some(partly_off_screen), None] {
        let made = h
            .engine
            .simulate_new_browser_at(profile, NewBrowserKind::Normal, asked)
            .expect("the extension's window");
        h.pump();
        let state = h.state();
        let window = state
            .windows
            .values()
            .find(|w| h.app.engine_window(&w.id) == Some(made))
            .expect("Ardia adopts the engine's window");
        assert_eq!(
            window.frame,
            asked.map(|_| Frame::new(-100.0, 210.0, 900.0, 700.0))
        );
    }
}

#[test]
fn closing_targets_in_engine_made_windows_closes_those_windows_without_new_pages() {
    let h = Harness::new("engine-made-windows");
    let main = h.window();
    let opener = h.open(&main, "https://opener.example/");
    let profile = h
        .engine
        .tab_info(h.live(&opener))
        .unwrap()
        .profile
        .expect("profile");
    let pages_before = h.state().tabs.len();
    let mut made = Vec::new();
    for index in 0..3 {
        let (engine_window, window) = engine_made_window(&h, profile);
        let target = h
            .engine
            .open_tab(
                engine_window,
                OpenTab {
                    url: format!("https://target-{index}.example/"),
                    profile,
                    foreground: true,
                    container: None,
                },
            )
            .unwrap();
        h.pump();
        made.push((window, target));
    }
    assert_eq!(h.windows(WindowKind::Main).len(), 4);
    for (window, target) in &made {
        let state = h.state();
        let tabs = &state.window(window.as_str()).expect("adopted").tab_ids;
        assert_eq!(tabs.len(), 1, "the target is the window's only tab");
        assert_eq!(h.app.engine_tab(&tabs[0]), Some(*target));
    }
    for (_, target) in &made {
        h.engine.close_now(*target).unwrap();
        h.pump();
    }
    let state = h.state();
    for (window, _) in &made {
        assert!(
            state.window(window.as_str()).is_none(),
            "closing the last target of an engine-made window closes the window instead of opening a new tab in it"
        );
    }
    assert_eq!(h.windows(WindowKind::Main), vec![main]);
    assert_eq!(
        state.tabs.len(),
        pages_before,
        "no page outlives its closed target"
    );
    assert!(state.tab(opener.as_str()).is_some());
}

#[test]
fn the_engine_closing_the_last_tab_of_an_ardia_window_still_keeps_the_window() {
    let h = Harness::new("engine-closes-ardia-tab");
    let main = h.window();
    let page = h.open(&main, "https://page.example/");
    let others: Vec<_> = h
        .state()
        .tabs
        .keys()
        .filter(|tab| **tab != page)
        .cloned()
        .collect();
    h.act(ardia_state::actions::Action::CloseTabs {
        tabs: others,
        last_closes_window: false,
    });
    h.engine.close_now(h.live(&page)).unwrap();
    h.pump();
    let state = h.state();
    assert!(state.tab(page.as_str()).is_none());
    let window = state
        .window(main.as_str())
        .expect("Ardia's own window stays");
    assert_eq!(
        window.tab_ids.len(),
        1,
        "it shows a new tab in place of the page"
    );
}

#[test]
fn a_blank_page_opened_in_an_engine_made_window_waits_for_its_address() {
    let _scope = ardia_app::control_scope::ControlScope::isolated();
    for (kind, shown_in) in [
        (NewBrowserKind::Normal, WindowKind::Main),
        (NewBrowserKind::Popup, WindowKind::LittleArdia),
    ] {
        let h = Harness::new("blank-page-popup");
        let opener = h.live(&h.open(&h.window(), "https://opener.example/"));
        let profile = h.engine.tab_info(opener).unwrap().profile;
        let made = h
            .engine
            .simulate_new_browser(profile, kind)
            .expect("the page's window");
        let page = h
            .engine
            .simulate_link_tab(made, opener, "new_window")
            .expect("the page's blank tab");
        h.pump();
        let state = h.state();
        let window = state
            .windows
            .values()
            .find(|w| h.app.engine_window(&w.id) == Some(made))
            .expect("Ardia adopts the engine's window");
        assert_eq!(window.kind, shown_in);
        let tab = state.active_tab(window.id.as_str()).expect("its tab");
        assert_eq!(h.app.engine_tab(&tab.id), Some(page));
        assert!(tab.awaits_page_address(), "{kind:?} shows the page's popup");
        assert!(!tab.shows_new_tab(), "{kind:?} never shows New Tab");
        assert!(
            !window.chrome.command_bar.open,
            "{kind:?} never covers the page's popup with the address bar"
        );
        let tab = tab.id.clone();
        h.engine.emit(EngineEvent::UrlChanged {
            tab: page,
            url: "https://popup.example/".into(),
        });
        h.pump();
        assert_eq!(h.state().tabs[&tab].url, "https://popup.example/");
        h.app.send(HostCommand::GoBack(tab.clone()));
        h.pump();
        assert!(
            h.state().tabs[&tab].shows_new_tab(),
            "Back in {kind:?} leads to New Tab, not to an empty page"
        );
    }
}

#[test]
fn a_window_the_engine_opens_without_a_page_behind_it_still_shows_new_tab() {
    let _scope = ardia_app::control_scope::ControlScope::isolated();
    let h = Harness::new("blank-engine-window");
    let opener = h.live(&h.open(&h.window(), "https://opener.example/"));
    let profile = h.engine.tab_info(opener).unwrap().profile.unwrap();
    let (made, window) = engine_made_window(&h, profile);
    h.engine
        .open_tab(
            made,
            OpenTab {
                url: String::new(),
                profile,
                foreground: true,
                container: None,
            },
        )
        .unwrap();
    h.pump();
    assert!(
        h.state()
            .active_tab(window.as_str())
            .unwrap()
            .shows_new_tab()
    );
}

fn private_blank_page(adoption: Option<Adoption>) -> (Harness, WindowId, EngineTabId) {
    let h = Harness::new("private-blank-page");
    h.app.run_command("newIncognitoWindow", None).unwrap();
    h.pump();
    let private = h.windows(WindowKind::Incognito)[0].clone();
    let opener = h.live(&h.open(&private, "https://private.example/"));
    let main = h.windows(WindowKind::Main)[0].clone();
    let page = h
        .engine
        .simulate_link_tab(
            h.app.engine_window(&main).unwrap(),
            opener,
            "foreground_tab",
        )
        .unwrap();
    h.engine.force_adoption(page, adoption);
    h.pump();
    (h, private, page)
}

#[test]
fn a_private_blank_page_moved_to_its_own_window_waits_for_its_address() {
    let _scope = ardia_app::control_scope::ControlScope::isolated();
    let (h, private, page) = private_blank_page(None);
    let state = h.state();
    let tab = state
        .tabs
        .values()
        .find(|tab| h.app.engine_tab(&tab.id) == Some(page))
        .expect("the private page keeps a tab");
    assert!(tab.is_incognito() && tab.window_id != private);
    assert!(tab.awaits_page_address());
    assert!(!tab.shows_new_tab());
}

#[test]
fn a_private_blank_page_that_cannot_move_leaves_a_usable_new_tab() {
    let _scope = ardia_app::control_scope::ControlScope::isolated();
    let (h, private, _) = private_blank_page(Some(Adoption::Refused));
    let made = h
        .windows(WindowKind::Incognito)
        .into_iter()
        .find(|window| *window != private)
        .expect("the window made for the page stays");
    let state = h.state();
    let tab = state.active_tab(made.as_str()).expect("its tab");
    assert!(!tab.live.opened_by_page);
    assert!(tab.shows_new_tab());
}
