use ardia_engine::desktop::original_of_private_profile;
use ardia_engine::{
    EngineBackend, EngineTabId, EngineWindowId, OfferClick, TabInfo, TabOffer,
};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::windows::WindowKind;
use ardia_state::{TabId, WindowId};

use crate::coordinator::{AppCoordinator, Owner, ShellEffect};

const CHROMIUM_NEW_TAB_HOSTS: [&str; 3] = ["newtab", "new-tab-page", "new-tab-page-third-party"];

fn adopts_engine_offers(backend: EngineBackend) -> bool {
    matches!(backend, EngineBackend::Linux | EngineBackend::Windows)
}

fn adopted_count(backend: EngineBackend) -> &'static str {
    match backend {
        EngineBackend::Windows => "windows_engine_tabs_adopted",
        _ => "linux_engine_tabs_adopted",
    }
}

fn rerouted_count(backend: EngineBackend) -> &'static str {
    match backend {
        EngineBackend::Windows => "windows_chromium_new_tabs_rerouted",
        _ => "linux_chromium_new_tabs_rerouted",
    }
}

pub fn is_chromium_new_tab_page(url: &str) -> bool {
    if ardia_state::tabs::is_new_tab_address(url) {
        return true;
    }
    let url = url.trim();
    let scheme = "chrome://";
    let Some(rest) = url
        .get(..scheme.len())
        .filter(|given| given.eq_ignore_ascii_case(scheme))
        .and_then(|_| url.get(scheme.len()..))
    else {
        return false;
    };
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    CHROMIUM_NEW_TAB_HOSTS
        .iter()
        .any(|known| host.eq_ignore_ascii_case(known))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OfferPrivacy {
    Regular,
    Private,
    Unknown,
}

impl AppCoordinator {
    pub(crate) fn finish_adopting_offer(&self, tab: ardia_engine::EngineTabId, inserted: bool) {
        let (adopted, new_tab_page) = {
            let mut bridge = self.bridge.lock();
            if !inserted {
                bridge.extension_windows.placements.remove(&tab);
                bridge.held_private_offers.remove(&tab);
                bridge.popup_offers.remove(&tab);
                bridge.web_app_links.remove(&tab);
            }
            let adopted = bridge.adopting_offers.remove(&tab);
            let new_tab_page = if inserted {
                bridge.new_tab_offers.contains(&tab)
            } else {
                bridge.new_tab_offers.remove(&tab)
            };
            (adopted, new_tab_page)
        };
        if adopted && inserted {
            ardia_telemetry::counts::count(if new_tab_page {
                rerouted_count(self.backend())
            } else {
                adopted_count(self.backend())
            });
        }
    }

    pub(crate) fn come_forward_for_web_app_link(
        &self,
        listed: &TabId,
        tab: ardia_engine::EngineTabId,
    ) {
        let Some(window) = self.bridge.lock().web_app_links.remove(&tab) else {
            return;
        };
        let state = self.store().snapshot();
        if (state.window(window.as_str())).is_some_and(|w| w.active_tab() == Some(listed)) {
            self.effect(ShellEffect::FocusWindowBehindWebApp { window });
        }
    }

    pub(crate) fn forget_new_tab_offer(&self, tab: ardia_engine::EngineTabId) {
        self.bridge.lock().new_tab_offers.remove(&tab);
    }

    pub(crate) fn take_tab_offer(&self, offer: TabOffer) {
        if !adopts_engine_offers(self.backend()) {
            log::info!("the engine offered a tab that this host doesn't adopt");
            return;
        }
        let Some(engine) = self.engine() else {
            return;
        };
        let refuse = |why: &str| {
            if let Err(problem) = engine.refuse_offer(&offer.id) {
                log::debug!("an offered tab ({why}) couldn't be refused: {problem}");
            }
        };
        let new_tab_page = is_chromium_new_tab_page(&offer.url);
        let mut held = false;
        let target = if new_tab_page {
            self.window_for_new_tab_offer(&offer)
                .and_then(|window| self.engine_window(&window).map(|engine| (engine, window)))
        } else {
            self.window_for_offer(&offer).or_else(|| {
                held = true;
                self.window_holding_private_offer(&offer)
            })
        };
        let Some((engine_window, window)) = target else {
            log::info!("the engine offered a tab while no Ardia window takes tabs");
            refuse("no window");
            return;
        };
        log::debug!(
            "an offered tab wants {window}: foreground {}, pop-up {:?}",
            offer.foreground,
            offer.popup
        );
        let from_a_page_here = !self.is_behind_its_web_app(&offer, &window);
        if from_a_page_here {
            self.note_offered_link_click(&offer);
        }
        match engine.adopt_offer(engine_window, &offer.id) {
            Ok(tab) => {
                if from_a_page_here {
                    self.note_offered_plain_click(tab, offer.click);
                } else {
                    self.note_clicked_outside_ardia(tab);
                }
                let mut bridge = self.bridge.lock();
                bridge.adopting_offers.insert(tab);
                if held {
                    bridge.held_private_offers.insert(tab);
                }
                if !from_a_page_here {
                    bridge.web_app_links.insert(tab, window.clone());
                }
                if new_tab_page {
                    bridge.new_tab_offers.insert(tab);
                }
                if let Some(popup) = offer.popup {
                    bridge.popup_offers.insert(tab, popup);
                }
                drop(bridge);
                let owner = (offer.profile_id).and_then(|profile| self.profile_owner(profile));
                if let Some(known) = owner {
                    self.bring_back_blocker(known.owner.original());
                }
                if offer.target_window == Some(engine_window) {
                    self.note_extension_tab_placement(tab, offer.before);
                }
                if new_tab_page {
                    log::info!(
                        "{tab}, Chromium's New Tab page, is joining {window} as Ardia's New Tab"
                    );
                } else {
                    log::info!("{tab}, which Chromium opened on its own, is joining {window}");
                }
            }
            Err(problem) => {
                log::warn!("a tab Chromium opened couldn't join {window}: {problem}");
                refuse("adoption failed");
            }
        }
    }

    fn is_behind_its_web_app(&self, offer: &TabOffer, window: &WindowId) -> bool {
        offer.foreground
            && offer.user_gesture
            && offer
                .opener
                .is_none_or(|page| offer.click != OfferClick::None && self.page_left_its_tab(page))
            && offer.popup.is_none()
            && offer.target_window.is_none()
            && crate::host_window::behind_an_engine_window(self, window)
    }

    fn page_left_its_tab(&self, page: ardia_engine::EngineTabId) -> bool {
        let state = self.shown_state();
        self.state_tab(page).is_some_and(|tab| {
            state
                .windows
                .values()
                .all(|window| !crate::reconcile::shown_tabs(&state, window).contains(&tab))
        })
    }

    pub(crate) fn window_for_new_tab_offer(&self, offer: &TabOffer) -> Option<WindowId> {
        let kind = match self.offer_privacy(offer) {
            OfferPrivacy::Regular => WindowKind::Main,
            OfferPrivacy::Private => WindowKind::Incognito,
            OfferPrivacy::Unknown => return None,
        };
        let browser = |engine_window: EngineWindowId| {
            self.attached_window_of_kind(engine_window, |shown| shown == kind)
        };
        offer
            .target_window
            .and_then(browser)
            .or_else(|| offer.window.and_then(browser))
            .or_else(|| self.window_for_new_tabs(offer.profile_id).and_then(browser))
            .or_else(|| {
                (kind == WindowKind::Main)
                    .then(|| self.window_for_new_tabs(None))
                    .flatten()
                    .and_then(browser)
            })
            .map(|(_, window)| window)
    }

    fn offer_privacy(&self, offer: &TabOffer) -> OfferPrivacy {
        let Some(profile) = offer.profile_id else {
            let private = original_of_private_profile(&offer.profile).is_some();
            return if private {
                OfferPrivacy::Unknown
            } else {
                OfferPrivacy::Regular
            };
        };
        match self.profile_owner(profile) {
            Some(known) if known.owner.is_private() => OfferPrivacy::Private,
            Some(_) => OfferPrivacy::Regular,
            None => OfferPrivacy::Unknown,
        }
    }

    pub(crate) fn window_for_offer(&self, offer: &TabOffer) -> Option<(EngineWindowId, WindowId)> {
        let privacy = self.offer_privacy(offer);
        let fits = move |kind: WindowKind| match privacy {
            OfferPrivacy::Regular => kind.has_tabs() && kind != WindowKind::Incognito,
            OfferPrivacy::Private => kind == WindowKind::Incognito,
            OfferPrivacy::Unknown => false,
        };
        let takes_tabs =
            |engine_window: EngineWindowId| self.attached_window_of_kind(engine_window, fits);
        offer
            .target_window
            .and_then(takes_tabs)
            .or_else(|| offer.window.and_then(takes_tabs))
            .or_else(|| {
                self.window_for_new_tabs(offer.profile_id)
                    .and_then(takes_tabs)
            })
            .or_else(|| {
                (privacy == OfferPrivacy::Regular)
                    .then(|| self.front_regular_window_taking_tabs())
                    .flatten()
            })
    }

    pub(crate) fn shelter_private_tab(
        &self,
        tab: EngineTabId,
        known: &Owner,
        info: &TabInfo,
        by_page: bool,
    ) {
        let Some((window, Some(placeholder))) =
            self.open_window_for(WindowKind::Incognito, Some(known), info.profile, None)
        else {
            log::warn!("{tab} is private but has no private window, so it closes");
            self.bridge.lock().closing_tabs.insert(tab);
            if let Some(engine) = self.engine() {
                let _ = engine.close_now(tab);
            }
            return;
        };
        log::info!("{tab} is private, so it moves to its own private window");
        self.mute_until_shown(tab);
        self.bridge.lock().strays.insert(window, tab);
        if by_page || !info.url.is_empty() {
            self.dispatch_quietly(Action::UpdatePage {
                tab: placeholder,
                update: PageUpdate {
                    opened_by_page: by_page.then_some(true),
                    url: (!info.url.is_empty()).then(|| info.url.clone()),
                    title: (!info.title.is_empty()).then(|| info.title.clone()),
                    ..PageUpdate::default()
                },
            });
        }
        self.mark_dirty();
    }

    fn mute_until_shown(&self, tab: EngineTabId) {
        if adopts_engine_offers(self.backend())
            && self
                .engine()
                .is_some_and(|engine| engine.set_muted(tab, true).is_ok())
        {
            self.bridge.lock().muted_strays.insert(tab);
        }
    }

    pub(crate) fn close_unless_private(&self, tab: EngineTabId, private: bool) -> bool {
        let held = self.bridge.lock().held_private_offers.remove(&tab);
        if !held || private {
            return false;
        }
        log::warn!("{tab} came from a private link but its profile is gone, so it closes");
        self.bridge.lock().closing_tabs.insert(tab);
        if let Some(engine) = self.engine() {
            let _ = engine.close_now(tab);
        }
        true
    }

    pub(crate) fn private_page_has_its_window(&self, page: EngineTabId, tab: Option<&TabId>) {
        let muted = self.bridge.lock().muted_strays.remove(&page);
        match (muted, tab) {
            (false, _) => {}
            (true, Some(tab)) => self.send_mute_again(tab),
            (true, None) => {
                if let Some(engine) = self.engine() {
                    let _ = engine.set_muted(page, false);
                }
            }
        }
    }

    fn window_holding_private_offer(&self, offer: &TabOffer) -> Option<(EngineWindowId, WindowId)> {
        self.profile_owner(offer.profile_id?)
            .filter(|known| known.certain && known.owner.is_private())?;
        offer
            .window
            .and_then(|window| self.attached_window_of_kind(window, WindowKind::has_tabs))
            .or_else(|| self.front_regular_window_taking_tabs())
    }

    fn attached_window_of_kind(
        &self,
        engine_window: EngineWindowId,
        wanted: impl Fn(WindowKind) -> bool,
    ) -> Option<(EngineWindowId, WindowId)> {
        let window = self.state_window(engine_window)?;
        self.store()
            .snapshot()
            .window(window.as_str())
            .is_some_and(|shown| wanted(shown.kind))
            .then_some((engine_window, window))
    }

    fn front_regular_window_taking_tabs(&self) -> Option<(EngineWindowId, WindowId)> {
        let state = self.store().snapshot();
        let bridge = self.bridge.lock();
        state
            .focus_order
            .iter()
            .chain(state.window_order.iter())
            .filter(|id| {
                state.window(id.as_str()).is_some_and(|shown| {
                    shown.kind.has_tabs() && shown.kind != WindowKind::Incognito
                })
            })
            .find_map(|id| {
                bridge
                    .windows
                    .by_left(id)
                    .map(|engine| (*engine, id.clone()))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension_windows::tests::{new_tab, new_window, settle, world_on};
    use crate::host_window::fake::{DesktopProfile, FakeHostWindowBridge};
    use ardia_engine::{EngineTabId, PageMessage, PopupBounds};

    #[derive(Clone, Copy)]
    struct Pages {
        shown: EngineTabId,
        moved_to_an_app: EngineTabId,
    }

    struct Case {
        name: &'static str,
        comes_forward: bool,
        peeks: bool,
        behind_the_web_app: bool,
        offer: fn(TabOffer, Pages, EngineWindowId) -> TabOffer,
    }

    impl Default for Case {
        fn default() -> Self {
            Self {
                name: "a link in a web app",
                comes_forward: false,
                peeks: false,
                behind_the_web_app: true,
                offer: |offer, _, _| offer,
            }
        }
    }

    fn cases() -> [Case; 9] {
        [
            Case {
                comes_forward: true,
                ..Case::default()
            },
            Case {
                name: "no web app covers Ardia",
                behind_the_web_app: false,
                ..Case::default()
            },
            Case {
                name: "an extension or a timer opened it",
                offer: |offer, _, _| TabOffer {
                    user_gesture: false,
                    ..offer
                },
                ..Case::default()
            },
            Case {
                name: "a link in an app that came from an Ardia tab",
                comes_forward: true,
                offer: |offer, pages, _| TabOffer {
                    opener: Some(pages.moved_to_an_app),
                    click: OfferClick::PlainMouse,
                    ..offer
                },
                ..Case::default()
            },
            Case {
                name: "a link clicked in the page Ardia shows",
                peeks: true,
                offer: |offer, pages, _| TabOffer {
                    opener: Some(pages.shown),
                    click: OfferClick::PlainMouse,
                    ..offer
                },
                ..Case::default()
            },
            Case {
                name: "a page in Ardia opened it by itself",
                offer: |offer, pages, _| TabOffer {
                    opener: Some(pages.moved_to_an_app),
                    user_gesture: false,
                    ..offer
                },
                ..Case::default()
            },
            Case {
                name: "an extension chose its window",
                offer: |offer, _, window| TabOffer {
                    target_window: Some(window),
                    ..offer
                },
                ..Case::default()
            },
            Case {
                name: "a tab behind",
                offer: |offer, _, _| TabOffer {
                    foreground: false,
                    ..offer
                },
                ..Case::default()
            },
            Case {
                name: "a popup",
                offer: |offer, _, _| TabOffer {
                    popup: Some(PopupBounds::default()),
                    ..offer
                },
                ..Case::default()
            },
        ]
    }

    #[test]
    fn only_a_link_from_a_web_app_over_ardia_brings_it_forward() {
        for (backend, desktop) in [
            (EngineBackend::Linux, DesktopProfile::LinuxX11),
            (EngineBackend::Windows, DesktopProfile::Windows),
        ] {
            for case in cases() {
                let _scope = crate::control_scope::ControlScope::isolated();
                let bridge = FakeHostWindowBridge::for_profile(desktop);
                bridge.set_behind_an_engine_window(case.behind_the_web_app);
                let _bridge = crate::host_window::install_test_bridge(bridge);
                let (app, engine, first) = world_on(true, backend);
                new_window(&app, "https://second.test/");
                let engine_window = app.engine_window(&first).unwrap();
                let state = app.store().snapshot();
                let moved = state.window(first.as_str()).unwrap().tab_ids[0].clone();
                let shown = new_tab(&app, &first, "https://shown.test/");
                let pages = Pages {
                    shown: app.engine_tab(&shown).unwrap(),
                    moved_to_an_app: app.engine_tab(&moved).unwrap(),
                };
                let profile = state.window(first.as_str()).unwrap().profile_id.clone();
                let profile = app.engine_profile(&profile).unwrap();
                app.dispatch_action(ardia_state::Action::UpdateSettings {
                    patch: ardia_state::settings::SettingsPatch::new()
                        .set("newTabLinksOpenIn", "peek"),
                    from_sync: false,
                })
                .unwrap();
                settle(&app);
                app.take_effects();
                let offer = TabOffer {
                    id: "ardiacore:80".into(),
                    url: "https://linked.test/".into(),
                    foreground: true,
                    user_gesture: true,
                    profile_id: Some(profile),
                    window: Some(engine_window),
                    ..TabOffer::default()
                };
                let offer = (case.offer)(offer, pages, engine_window);
                let opener = offer.opener.and_then(|page| app.state_tab(page));
                if let Some(page) = offer.opener.filter(|_| offer.click != OfferClick::None) {
                    let note = PageMessage {
                        kind: "linkClick".into(),
                        json: serde_json::json!({ "url": offer.url, "mouse": true }).to_string(),
                        frame_id: String::new(),
                        main_frame: true,
                        origin: None,
                    };
                    app.note_link_click_message(page, &note);
                    crate::peek_links::note_mouse_up(0, std::time::Instant::now());
                }
                let before = app.store().snapshot().tabs.len();
                engine.offer_tab(offer, profile);
                settle(&app);
                let name = format!("{backend:?}: {}", case.name);
                let state = app.store().snapshot();
                assert_eq!(state.tabs.len(), before + 1, "{name}");
                if case.comes_forward {
                    let window = state.window(first.as_str()).unwrap();
                    let shown: Vec<&str> = crate::reconcile::shown_tabs(&state, window)
                        .iter()
                        .map(|tab| state.tab(tab.as_str()).unwrap().url.as_str())
                        .collect();
                    assert_eq!(shown, ["https://linked.test/"], "{name}");
                    let opened = &crate::reconcile::shown_tabs(&state, window)[0];
                    assert_eq!(
                        state.tab(opened.as_str()).unwrap().opener_id,
                        opener,
                        "{name}"
                    );
                }
                assert_eq!(
                    state.shown_peek(first.as_str()).is_some(),
                    case.peeks,
                    "{name}"
                );
                let raised: Vec<_> = (app.take_effects().into_iter())
                    .filter_map(|effect| match effect {
                        ShellEffect::FocusWindowBehindWebApp { window } => Some(window),
                        _ => None,
                    })
                    .collect();
                let expected = Vec::from_iter(case.comes_forward.then_some(first));
                assert_eq!(raised, expected, "{name}");
            }
        }
    }

    #[test]
    fn a_web_app_link_a_rule_cancels_never_brings_ardia_forward() {
        for (url, opens) in [("https://a.test/", true), ("https://b.test/", false)] {
            let _scope = crate::control_scope::ControlScope::isolated();
            let bridge = FakeHostWindowBridge::for_profile(DesktopProfile::LinuxX11);
            bridge.set_behind_an_engine_window(true);
            let _bridge = crate::host_window::install_test_bridge(bridge);
            let dir = tempfile::tempdir().unwrap();
            let engine = std::sync::Arc::new(
                ardia_engine::MockBrowserEngine::started().reporting(EngineBackend::Linux),
            );
            let app = crate::launch_open::tests::app_with_hooks_on(
                dir.path(),
                serde_json::json!({ "hooks": [
                    { "name": "Block", "on": "tab.opening", "match": ["*://b.test/*"], "cancel": true }
                ] }),
                engine.clone(),
            );
            let window = app.store().snapshot().window_order[0].clone();
            let page = new_tab(&app, &window, "https://mail.test/");
            new_tab(&app, &window, "https://shown.test/");
            let state = app.store().snapshot();
            let profile = state.window(window.as_str()).unwrap().profile_id.clone();
            let profile = app.engine_profile(&profile).unwrap();
            app.take_effects();
            let before = state.tabs.len();
            engine.offer_tab(
                TabOffer {
                    id: "ardiacore:81".into(),
                    url: url.into(),
                    foreground: true,
                    user_gesture: true,
                    profile_id: Some(profile),
                    opener: app.engine_tab(&page),
                    click: OfferClick::PlainMouse,
                    window: app.engine_window(&window),
                    ..TabOffer::default()
                },
                profile,
            );
            settle(&app);
            assert_eq!(app.store().snapshot().tabs.len() > before, opens, "{url}");
            let raised = (app.take_effects().iter())
                .any(|effect| matches!(effect, ShellEffect::FocusWindowBehindWebApp { .. }));
            assert_eq!(raised, opens, "{url}");
            assert!(app.bridge.lock().web_app_links.is_empty(), "{url}");
        }
    }

    #[test]
    fn every_spelling_of_chromiums_new_tab_page_counts() {
        for url in [
            "chrome://newtab/",
            "chrome://new-tab-page/",
            "CHROME://New-Tab-Page",
            "chrome://new-tab-page-third-party/?x=1",
            "chrome://newtab/#most-visited",
        ] {
            assert!(is_chromium_new_tab_page(url), "{url}");
        }
        for url in [
            "https://new-tab-page.example/",
            "chrome://new-tab-pages/",
            "chrome://history/",
            "about:blank",
            "",
        ] {
            assert!(!is_chromium_new_tab_page(url), "{url}");
        }
    }
}
