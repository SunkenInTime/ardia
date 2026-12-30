use engine::{EngineTabId, EngineWindowId, PopupBounds, TabInfo};
use platform::LogicalRect;
use state::actions::{Action, PageUpdate};
use state::model::Frame;
use state::windows::WindowKind;
use state::{TabId, WindowId};
use theme::layout::{LITTLE_ARDIA_BAR_HEIGHT, LITTLE_ARDIA_DEFAULT_SIZE, LITTLE_ARDIA_MIN_SIZE};

use crate::control_decide::{Opening, OpeningAsk};
use crate::coordinator::AppCoordinator;
use crate::events_pump::{PendingLink, is_blank_link};

fn popup_frame(asked: PopupBounds, home: LogicalRect, inset: f32, scale: f32) -> Frame {
    let side = |asked: Option<f64>, axis: usize, around: f32| {
        let usable = asked.filter(|side| side.is_finite() && *side > 0.0);
        usable
            .map_or(f64::from(LITTLE_ARDIA_DEFAULT_SIZE[axis]), |side| {
                side + f64::from(around * scale)
            })
            .max(f64::from(LITTLE_ARDIA_MIN_SIZE[axis]))
    };
    let width = side(asked.width, 0, 2.0 * inset);
    let height = side(asked.height, 1, LITTLE_ARDIA_BAR_HEIGHT + inset);
    let place = |asked: Option<f64>, start: f64, room: f64, own: f64| {
        asked
            .filter(|at| at.is_finite())
            .unwrap_or_else(|| start + ((room - own) / 2.0).max(0.0))
            .round()
    };
    Frame::new(
        place(asked.x, home.x, home.width, width),
        place(asked.y, home.y, home.height, height),
        width,
        height,
    )
}

impl AppCoordinator {
    pub(crate) fn opens_popup_window(
        &self,
        window: EngineWindowId,
        tab: EngineTabId,
        opener: Option<EngineTabId>,
        info: &TabInfo,
    ) -> bool {
        let asked = self.bridge.lock().popup_offers.remove(&tab);
        if self.popups_open_as_tabs() {
            telemetry::counts::count("popups_opened_as_tabs");
            return false;
        }
        if let Some(opened) = self.opens_page_popup(tab, asked, window, opener, info) {
            return opened;
        }
        let Some(engine) = self.engine() else {
            return false;
        };
        let action = engine::TabAction::OpenPopupWindow {
            home: window,
            opener,
        };
        match engine.tab_action(tab, action) {
            Ok(true) => {
                telemetry::counts::count("popup_windows_opened");
                self.note_share_popup(tab, window, opener);
                true
            }
            Ok(false) => {
                telemetry::counts::count("popup_windows_listed_as_tabs");
                false
            }
            Err(problem) => {
                log::debug!(
                    "{tab} couldn't open as a popup window, so it opens as a tab: {problem}"
                );
                telemetry::counts::count("popup_windows_listed_as_tabs");
                false
            }
        }
    }

    fn opens_page_popup(
        &self,
        tab: EngineTabId,
        asked: Option<PopupBounds>,
        home: EngineWindowId,
        opener: Option<EngineTabId>,
        info: &TabInfo,
    ) -> Option<bool> {
        let opened = self.decides_page_popup(tab, asked?, home, opener, info, true);
        if !opened {
            telemetry::counts::count("popup_windows_listed_as_tabs");
        }
        Some(opened)
    }

    pub(crate) fn opens_waiting_popup(
        &self,
        tab: EngineTabId,
        pending: &PendingLink,
        info: &TabInfo,
    ) -> bool {
        let Some(asked) = self.bridge.lock().popup_offers.remove(&tab) else {
            return false;
        };
        self.engine_window(&pending.window).is_some_and(|home| {
            self.decides_page_popup(tab, asked, home, pending.opener_engine, info, false)
        })
    }

    fn decides_page_popup(
        &self,
        tab: EngineTabId,
        asked: PopupBounds,
        engine_home: EngineWindowId,
        engine_opener: Option<EngineTabId>,
        info: &TabInfo,
        wait_for_address: bool,
    ) -> bool {
        let Some(home) = self.state_window(engine_home) else {
            return false;
        };
        let state = self.store().snapshot();
        if state
            .window(home.as_str())
            .is_none_or(|window| window.kind == WindowKind::Incognito)
        {
            return false;
        }
        let opener = engine_opener.and_then(|opener| self.state_tab(opener));
        if wait_for_address
            && is_blank_link(&info.url)
            && let Some(opener) = opener.clone()
            && self.has_rules_for("tab.opening")
        {
            let pending = PendingLink {
                window: home,
                opener,
                opener_engine: engine_opener,
                profile: None,
                container: None,
                disposition: "popup".to_owned(),
                app_link: false,
            };
            {
                let mut bridge = self.bridge.lock();
                bridge.popup_offers.insert(tab, asked);
                bridge
                    .pending_links
                    .insert(tab, crate::counted::Counted::new(pending));
            }
            self.settle_pending_link_by_deadline(tab);
            return true;
        }
        let ask = OpeningAsk {
            url: info.url.clone(),
            via: "link",
            window: Some(home.clone()),
            tab: opener.clone(),
            profile: opener
                .as_ref()
                .and_then(|opener| state.tab(opener.as_str()))
                .map(|opener| opener.profile_id.clone()),
        };
        let info = info.clone();
        self.decide_opening_then(ask, move |me, verdict| {
            if !me.link_tab_waiting(tab) {
                return;
            }
            let rewrite = match verdict {
                Some(Opening::Cancel) => {
                    me.bridge.lock().closing_tabs.insert(tab);
                    if let Some(engine) = me.engine() {
                        let _ = engine.close_now(tab);
                    }
                    return;
                }
                Some(Opening::Url(target)) => Some(target),
                None => None,
            };
            if !me.page_popup_window(tab, asked, home, opener, info, rewrite) {
                me.forget_stray_rewrite(tab);
                telemetry::counts::count("popup_windows_listed_as_tabs");
                me.on_tab_inserted(engine_home, tab, engine_opener, "foreground_tab");
            }
        });
        true
    }

    fn page_popup_window(
        &self,
        tab: EngineTabId,
        asked: PopupBounds,
        home: WindowId,
        opener: Option<TabId>,
        mut info: TabInfo,
        rewrite: Option<String>,
    ) -> bool {
        if let Some(target) = rewrite {
            self.note_stray_rewrite(tab, &info.url, &target);
            info.url = target;
            info.title.clear();
        }
        let state = self.store().snapshot();
        let profile = opener
            .as_ref()
            .and_then(|opener| state.tab(opener.as_str()))
            .map(|opener| opener.profile_id.clone())
            .or_else(|| {
                let known = self.profile_owner(info.profile?)?;
                Some(known.owner.original().clone())
            });
        let around = crate::host_window::geometry(self, &home)
            .map(|geometry| geometry.frame)
            .unwrap_or_default();
        let inset = state.settings.page_frame_inset(false, false);
        let scale = ui::scale::sanitize(state.settings.interface_scale);
        let opened = self.store().dispatch(Action::OpenWindow {
            kind: WindowKind::LittleArdia,
            profile,
            url: None,
            frame: Some(popup_frame(asked, around, inset, scale)),
        });
        let Some((popup, Some(placeholder))) = opened
            .ok()
            .and_then(|outcome| outcome.window.map(|window| (window, outcome.tab)))
        else {
            return false;
        };
        self.give_opener_container(&placeholder, opener.as_ref());
        {
            let mut bridge = self.bridge.lock();
            bridge
                .placeholders
                .insert(popup.clone(), placeholder.clone());
            bridge.strays.insert(popup, tab);
        }
        self.dispatch_quietly(Action::UpdatePage {
            tab: placeholder.clone(),
            update: PageUpdate {
                opened_by_page: Some(true),
                url: (!info.url.is_empty()).then(|| info.url.clone()),
                title: (!info.title.is_empty()).then(|| info.title.clone()),
                ..PageUpdate::default()
            },
        });
        self.note_page_made_tab(&placeholder, state::model::PageEngine::Chromium);
        telemetry::counts::count("popup_windows_opened");
        self.mark_dirty();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;
    use std::time::Instant;

    use crate::app_commands::tests::write_approved_hooks;
    use crate::extension_windows::tests::{act, engine_tab, new_tab, settle, world_in};
    use engine::{
        Adoption, BrowserEngine as _, EngineBackend, EngineEvent, MockBrowserEngine, TabOffer,
    };
    use serde_json::json;
    use state::windows::BrowserWindow;

    const SIGN_IN: &str = "https://sign-in.test/";

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum AddressArrives {
        WithTheOffer,
        BeforeItIsListed,
        WhileItsWindowGetsReady,
        OnceItIsShown,
    }

    struct Popup {
        app: Arc<AppCoordinator>,
        engine: Arc<MockBrowserEngine>,
        page: EngineTabId,
        home: WindowId,
        opener: TabId,
        windows: usize,
    }

    impl Popup {
        fn window(&self) -> Option<Arc<BrowserWindow>> {
            let state = self.app.store().snapshot();
            let tab = self.app.state_tab(self.page)?;
            let listed = state.tab(tab.as_str())?;
            state.windows.get(&listed.window_id).cloned()
        }

        fn windows_opened(&self) -> usize {
            self.app.store().snapshot().window_order.len() - self.windows
        }

        fn at(&self, now: Instant) {
            self.app.set_clock(move || now);
            settle(&self.app);
            self.app.poll_parked();
            settle(&self.app);
        }

        fn let_it_move(&self) {
            self.engine.force_adoption(self.page, None);
            self.app.mark_dirty();
            settle(&self.app);
        }
    }

    fn offered(backend: EngineBackend, as_tabs: bool, home: WindowKind, url: &str) -> Popup {
        offered_in(None, backend, as_tabs, home, url)
    }

    fn offered_in(
        data_dir: Option<std::path::PathBuf>,
        backend: EngineBackend,
        as_tabs: bool,
        home: WindowKind,
        url: &str,
    ) -> Popup {
        let (app, engine, first) = world_in(data_dir, true, backend);
        app.dispatch_quietly(Action::UpdateSettings {
            patch: state::settings::SettingsPatch::new().set("popupsOpenAsTabs", as_tabs),
            from_sync: false,
        });
        let home = match home {
            WindowKind::Main => first,
            kind => {
                act(
                    &app,
                    Action::OpenWindow {
                        kind,
                        profile: None,
                        url: None,
                        frame: None,
                    },
                );
                app.store().snapshot().window_order.last().unwrap().clone()
            }
        };
        let opener = new_tab(&app, &home, "https://page.test/");
        settle(&app);
        let opener_page = engine_tab(&app, &opener);
        let profile = engine.tab_info(opener_page).unwrap().profile.unwrap();
        let windows = app.store().snapshot().window_order.len();
        let offer = TabOffer {
            id: "offered:9".into(),
            url: url.into(),
            foreground: true,
            profile_id: Some(profile),
            opener: Some(opener_page),
            window: app.engine_window(&home),
            wants_window: true,
            popup: Some(asked(None, None, Some([500.0, 600.0]))),
            ..TabOffer::default()
        };
        engine.offer_tab(offer.clone(), profile);
        app.take_tab_offer(offer);
        let page = *app.bridge.lock().popup_offers.keys().next().unwrap();
        engine.force_adoption(page, Some(Adoption::Busy));
        Popup {
            app,
            engine,
            page,
            home,
            opener,
            windows,
        }
    }

    const DESKTOPS: [EngineBackend; 2] = [EngineBackend::Linux, EngineBackend::Windows];

    #[test]
    fn a_popup_shows_its_address_and_no_search_bar_whenever_the_address_arrives() {
        for backend in DESKTOPS {
            for arrives in [
                AddressArrives::WithTheOffer,
                AddressArrives::BeforeItIsListed,
                AddressArrives::WhileItsWindowGetsReady,
                AddressArrives::OnceItIsShown,
            ] {
                let _scope = crate::control_scope::ControlScope::isolated();
                let first = if arrives == AddressArrives::WithTheOffer {
                    SIGN_IN
                } else {
                    ""
                };
                let popup = offered(backend, false, WindowKind::Main, first);
                let load = || popup.engine.load_url(popup.page, SIGN_IN, false).unwrap();
                if arrives == AddressArrives::BeforeItIsListed {
                    load();
                }
                settle(&popup.app);
                if arrives == AddressArrives::WhileItsWindowGetsReady {
                    load();
                    settle(&popup.app);
                }
                popup.let_it_move();
                if arrives == AddressArrives::OnceItIsShown {
                    load();
                    settle(&popup.app);
                }
                let window = popup.window().expect("the pop-up is listed");
                let state = popup.app.store().snapshot();
                let shown = state.active_tab(window.id.as_str()).unwrap();
                assert_eq!(shown.url, SIGN_IN, "{backend:?} {arrives:?}");
                assert_eq!(popup.app.engine_tab(&shown.id), Some(popup.page));
                assert!(!window.chrome.command_bar.open, "{arrives:?}");
                assert_eq!(window.kind, WindowKind::LittleArdia);
                assert!(window.frame.is_some_and(|frame| frame.width >= 500.0));
                assert_eq!(popup.windows_opened(), 1);
                assert!(popup.app.bridge.lock().popup_offers.is_empty());
            }
        }
    }

    #[test]
    fn a_popup_opens_as_the_selected_tab_where_the_person_wants_tabs() {
        for backend in DESKTOPS {
            let _scope = crate::control_scope::ControlScope::isolated();
            let popup = offered(backend, true, WindowKind::Main, SIGN_IN);
            settle(&popup.app);
            let window = popup.window().expect("the pop-up is listed");
            assert_eq!((&window.id, popup.windows_opened()), (&popup.home, 0));
            let shown = popup.app.store().snapshot();
            let shown = shown.active_tab(window.id.as_str()).unwrap().id.clone();
            assert_eq!(popup.app.engine_tab(&shown), Some(popup.page));
            assert!(popup.app.bridge.lock().popup_offers.is_empty());
        }
    }

    #[test]
    fn a_popup_follows_the_rules_for_opening_a_link_even_when_its_address_comes_late() {
        for (backend, first) in DESKTOPS.map(|on| [(on, SIGN_IN), (on, "")]).concat() {
            let _scope = crate::control_scope::ControlScope::isolated();
            let dir = tempfile::tempdir().unwrap();
            let under = |rule: serde_json::Value| {
                write_approved_hooks(dir.path(), json!({ "hooks": [rule] }));
                let data = Some(dir.path().to_path_buf());
                let popup = offered_in(data, backend, false, WindowKind::Main, first);
                popup.at(Instant::now());
                if first.is_empty() {
                    assert_eq!(popup.windows_opened(), 0, "it waits for its address");
                    popup.engine.load_url(popup.page, SIGN_IN, false).unwrap();
                    settle(&popup.app);
                }
                popup
            };
            let sign_in = format!("{SIGN_IN}*");
            let blocked = under(json!({
                "name": "Block", "on": "tab.opening", "match": [sign_in], "cancel": true
            }));
            assert_eq!(blocked.windows_opened(), 0);
            assert!(blocked.window().is_none());
            assert!(blocked.engine.tab_info(blocked.page).is_err(), "it closed");

            let target = "https://elsewhere.test/";
            let sent = under(json!({
                "name": "Send", "on": "tab.opening",
                "rewrite": [{ "match": sign_in, "to": target }]
            }));
            sent.let_it_move();
            let window = sent.window().expect("the pop-up is listed");
            assert_eq!(window.kind, WindowKind::LittleArdia);
            assert_eq!(sent.engine.tab_info(sent.page).unwrap().url, target);
            let shown = sent.app.store().snapshot();
            assert_eq!(shown.active_tab(window.id.as_str()).unwrap().url, target);
            assert!(sent.app.bridge.lock().popup_offers.is_empty());
        }
    }

    #[test]
    fn a_popup_that_stays_blank_opens_after_the_wait_when_there_are_rules() {
        for backend in DESKTOPS {
            let _scope = crate::control_scope::ControlScope::isolated();
            let dir = tempfile::tempdir().unwrap();
            let rule = json!({
                "name": "Block", "on": "tab.opening", "match": [format!("{SIGN_IN}*")], "cancel": true
            });
            write_approved_hooks(dir.path(), json!({ "hooks": [rule] }));
            let data = Some(dir.path().to_path_buf());
            let popup = offered_in(data, backend, false, WindowKind::Main, "");
            let now = Instant::now();
            popup.at(now);
            assert_eq!(popup.windows_opened(), 0, "it waits for its address");
            popup.at(now + crate::events_pump::LINK_URL_WAIT);
            popup.let_it_move();
            assert_eq!(popup.windows_opened(), 1);
            let window = popup.window().expect("the pop-up is listed");
            assert_eq!(window.kind, WindowKind::LittleArdia);
            assert!(popup.app.bridge.lock().popup_offers.is_empty());
        }
    }

    #[test]
    fn a_popup_sent_on_while_its_window_opens_shows_where_it_landed() {
        for backend in DESKTOPS {
            let _scope = crate::control_scope::ControlScope::isolated();
            let popup = offered(backend, false, WindowKind::Main, SIGN_IN);
            settle(&popup.app);
            let landed = "https://sign-in.test/callback";
            popup.engine.load_url(popup.page, landed, false).unwrap();
            settle(&popup.app);
            popup.let_it_move();
            let window = popup.window().expect("the pop-up is listed");
            let state = popup.app.store().snapshot();
            assert_eq!(state.active_tab(window.id.as_str()).unwrap().url, landed);
        }
    }

    #[test]
    fn a_popup_that_went_blank_while_its_window_opened_never_shows_the_address_it_was_offered() {
        for backend in DESKTOPS {
            let _scope = crate::control_scope::ControlScope::isolated();
            let popup = offered(backend, false, WindowKind::Main, SIGN_IN);
            settle(&popup.app);
            let blank = "about:blank";
            popup.engine.load_url(popup.page, blank, false).unwrap();
            settle(&popup.app);
            popup.let_it_move();
            let window = popup.window().expect("the pop-up is listed");
            let state = popup.app.store().snapshot();
            assert_eq!(state.active_tab(window.id.as_str()).unwrap().url, blank);
        }
    }

    #[test]
    fn a_private_pages_popup_stays_in_its_private_window() {
        for backend in DESKTOPS {
            let _scope = crate::control_scope::ControlScope::isolated();
            let popup = offered(backend, false, WindowKind::Incognito, SIGN_IN);
            settle(&popup.app);
            let window = popup.window().expect("the pop-up is listed");
            assert_eq!((&window.id, popup.windows_opened()), (&popup.home, 0));
            assert_eq!(window.kind, WindowKind::Incognito);
        }
    }

    #[test]
    fn a_popup_that_closes_at_any_moment_takes_its_window_along_and_leaves_its_opener() {
        for backend in DESKTOPS {
            for moment in 0..3 {
                let _scope = crate::control_scope::ControlScope::isolated();
                let popup = offered(backend, false, WindowKind::Main, "");
                if moment > 0 {
                    settle(&popup.app);
                }
                if moment > 1 {
                    popup.let_it_move();
                }
                popup.engine.close_now(popup.page).unwrap();
                popup
                    .engine
                    .emit(EngineEvent::TabWillClose { tab: popup.page });
                settle(&popup.app);
                assert_eq!(popup.windows_opened(), 0, "{backend:?} {moment}");
                assert!(popup.app.engine_tab(&popup.opener).is_some());
                let bridge = popup.app.bridge.lock();
                assert!(bridge.popup_offers.is_empty() && bridge.strays.is_empty());
            }
        }
    }

    fn asked(x: Option<f64>, y: Option<f64>, size: Option<[f64; 2]>) -> PopupBounds {
        PopupBounds {
            x,
            y,
            width: size.map(|size| size[0]),
            height: size.map(|size| size[1]),
        }
    }

    #[test]
    fn a_popup_gets_the_room_its_page_asked_for_below_the_bar() {
        let home = LogicalRect::new(100.0, 50.0, 1200.0, 800.0);
        let bar = f64::from(LITTLE_ARDIA_BAR_HEIGHT);
        let placed = popup_frame(
            asked(Some(30.0), Some(40.0), Some([500.0, 600.0])),
            home,
            9.0,
            1.0,
        );
        assert_eq!(placed, Frame::new(30.0, 40.0, 518.0, 609.0 + bar));
        let centered = popup_frame(asked(None, None, Some([500.0, 600.0])), home, 9.0, 1.0);
        assert_eq!(centered, Frame::new(441.0, 127.0, 518.0, 609.0 + bar));
        let larger = popup_frame(asked(None, None, Some([500.0, 600.0])), home, 9.0, 1.5);
        assert_eq!(
            [larger.width, larger.height],
            [527.0, 613.5 + bar * 1.5],
            "a larger interface takes nothing from the page"
        );
    }

    #[test]
    fn a_popup_never_opens_too_small_to_use() {
        let home = LogicalRect::new(0.0, 0.0, 400.0, 200.0);
        let [width, height] = LITTLE_ARDIA_MIN_SIZE.map(f64::from);
        for size in [[1.0, 1.0], [f64::NAN, -4.0]] {
            let frame = popup_frame(asked(None, None, Some(size)), home, 9.0, 1.0);
            assert!(frame.width >= width && frame.height >= height);
            assert_eq!([frame.x, frame.y], [0.0, 0.0]);
        }
        let [width, height] = LITTLE_ARDIA_DEFAULT_SIZE.map(f64::from);
        let unsized_popup = popup_frame(asked(None, None, None), home, 9.0, 1.0);
        assert_eq!([unsized_popup.width, unsized_popup.height], [width, height]);
    }
}
