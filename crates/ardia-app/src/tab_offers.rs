use ardia_engine::desktop::original_of_private_profile;
use ardia_engine::{EngineBackend, EngineTabId, EngineWindowId, TabInfo, TabOffer};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::windows::WindowKind;
use ardia_state::{TabId, WindowId};

use crate::coordinator::{AppCoordinator, Owner};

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
        self.note_offered_link_click(&offer);
        match engine.adopt_offer(engine_window, &offer.id) {
            Ok(tab) => {
                self.note_offered_plain_click(tab, offer.click);
                let mut bridge = self.bridge.lock();
                bridge.adopting_offers.insert(tab);
                if held {
                    bridge.held_private_offers.insert(tab);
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
            self.open_window_for(WindowKind::Incognito, Some(known), info.profile)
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
