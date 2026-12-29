pub use ardia_webkit::services::*;
use std::time::Duration;

use crate::coordinator::AppCoordinator;
use ardia_state::TabId;

pub fn later(
    coordinator: &AppCoordinator,
    delay: Duration,
    job: impl FnOnce(&AppCoordinator) + Send + 'static,
) {
    coordinator.later_under("ardia-webkit-services", crate::counted::token(), delay, job);
}

impl AppCoordinator {
    pub(crate) fn on_webkit_message(&self, tab: &TabId, message: PageMessage) {
        if message.autofill {
            self.webkit_autofill_message(tab, &message);
            return;
        }
        match message.kind.as_str() {
            "nowPlaying" | "media" | "pip" => self.webkit_media_message(tab, &message),
            "loginField" if message.main_frame => self.webkit_login_field(tab, &message),
            "loginSubmit" if message.main_frame => self.webkit_login_submitted(tab, &message),
            "notification" if message.main_frame => self.webkit_notification(tab, &message),
            "mediaFault" => self.webkit_media_fault(tab, &message),
            "scroll" if message.main_frame => self.note_scroll_direction(tab, &message.data),
            "typed" => self.webkit_typed_in(tab),
            "status" => {
                let text = message.data.get("text").and_then(serde_json::Value::as_str);
                self.note_webkit_link_address(tab, text.unwrap_or_default());
            }
            "selection" if message.main_frame => {
                self.note_page_selection(tab, &message.data.to_string());
            }
            _ => {}
        }
    }

    pub(crate) fn webkit_media_fault(&self, tab: &TabId, message: &PageMessage) {
        use crate::webkit::telemetry::{
            known_media_fault, media_fault_site, note_webkit_media_fault,
        };
        let Some(origin) = message.origin.as_deref() else {
            return;
        };
        let Some(site) = media_fault_site(origin) else {
            return;
        };
        let Some(reason) = message
            .data
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .filter(|reason| known_media_fault(reason))
        else {
            return;
        };
        let state = self.store().snapshot();
        let Some(page) = state.tab(tab.as_str()) else {
            return;
        };
        let muted = page.muted;
        let private = page.profile_id.is_incognito();
        let top_host = url::Url::parse(message.page_url.as_deref().unwrap_or(&page.url))
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_default();
        let blocker_active = self
            .content_blocker_view()
            .is_some_and(|view| view.enabled && !view.allows(&top_host))
            && crate::webkit::content_rules::is_filtering();
        note_webkit_media_fault(reason, muted, blocker_active);
        if !private {
            self.bridge
                .lock()
                .media
                .webkit_faults
                .note(reason, site, muted, blocker_active);
        }
    }

    pub(crate) fn webkit_services_committed(&self, tab: &TabId) {
        ardia_ui::host::UiHost::reveal_toolbar(self, tab);
        self.note_webkit_link_address(tab, "");
        self.note_page_selection(tab, "null");
        self.webkit_media_committed(tab);
        self.webkit_share_notification_permission(tab);
        self.webkit_logins_committed(tab);
        self.webkit_typing_left(tab);
    }

    pub(crate) fn webkit_services_closed(&self, tab: &TabId) {
        forget_frames(tab);
        self.webkit_logins_closed(tab);
        self.webkit_typing_left(tab);
        self.webkit_media_closed(tab);
        self.forget_page_overlay(tab);
    }
}

#[cfg(test)]
pub use crate::platform::webkit_host::page_url;

#[cfg(test)]
mod tests {
    use crate::tab_lifecycle::tests::World;

    fn says(world: &World, kind: &str, data: serde_json::Value, main_frame: bool) {
        assert!(super::OWNED_KINDS.contains(&kind), "{kind}");
        world.app.on_webkit_message(
            &world.front,
            super::PageMessage {
                kind: kind.into(),
                data,
                frame: "webkit".into(),
                main_frame,
                origin: None,
                autofill: false,
                page_url: None,
            },
        );
    }

    #[test]
    fn a_webkit_page_shows_the_address_of_the_link_under_the_pointer() {
        let world = World::new(1);
        let shown = || world.app.page_overlay_of(&world.front).status;
        let link = serde_json::json!({ "text": "https://example.com/a" });
        for main_frame in [true, false] {
            says(&world, "status", link.clone(), main_frame);
            assert_eq!(shown().as_deref(), Some("https://example.com/a"));
            says(
                &world,
                "status",
                serde_json::json!({ "text": "" }),
                main_frame,
            );
            assert_eq!(shown(), None);
        }
        let secret = serde_json::json!({ "text": "otpauth://totp/me?secret=ABC" });
        says(&world, "status", secret, true);
        assert_eq!(shown().as_deref(), Some("otpauth:"));
        says(&world, "status", serde_json::json!(7), true);
        assert_eq!(shown(), None);
        says(&world, "status", link, true);
        world.app.webkit_services_committed(&world.front);
        assert_eq!(shown(), None, "another page opened");
    }

    #[test]
    fn a_webkit_page_offers_to_search_the_selected_text() {
        let world = World::new(1);
        let selected = || {
            let selection = world.app.page_selection_for(&world.front);
            selection.map(|selection| (selection.text, selection.rect.y))
        };
        let rect = serde_json::json!({ "x": 10, "y": 20, "width": 30, "height": 8 });
        let words = serde_json::json!({ "text": " two words ", "rect": rect });
        says(&world, "selection", words.clone(), false);
        assert_eq!(selected(), None, "a frame's rectangle isn't the page's");
        says(&world, "selection", words.clone(), true);
        assert_eq!(selected(), Some(("two words".into(), 20.0)));
        says(&world, "selection", serde_json::Value::Null, true);
        assert_eq!(selected(), None);
        says(&world, "selection", words, true);
        world.app.webkit_services_committed(&world.front);
        assert_eq!(selected(), None, "another page opened");
    }

    fn fault(origin: &str, reason: &str) -> super::PageMessage {
        super::PageMessage {
            kind: "mediaFault".into(),
            data: serde_json::json!({ "reason": reason }),
            frame: "f1".into(),
            main_frame: false,
            origin: Some(origin.into()),
            autofill: false,
            page_url: None,
        }
    }

    #[test]
    fn a_streaming_sites_media_fault_shows_in_copy_diagnostics_with_its_site() {
        use std::sync::Arc;
        let store = Arc::new(ardia_state::BrowserStore::in_memory(
            ardia_state::BrowserState::from_session(
                ardia_state::persistence::session::SessionData::fresh(
                    ardia_state::persistence::session::LoadOptions::default(),
                ),
                1_795_000_000_000,
            ),
            ardia_state::ids::IdGen::with_launch("unit"),
        ));
        let engine: Arc<dyn ardia_engine::BrowserEngine> =
            Arc::new(ardia_engine::MockBrowserEngine::started());
        let app = crate::coordinator::AppCoordinator::new(
            store,
            engine,
            crate::coordinator::CoordinatorConfig::default(),
        );
        app.start();
        app.pump();
        app.dispatch_action(ardia_state::Action::OpenWindow {
            kind: ardia_state::windows::WindowKind::Main,
            profile: None,
            url: Some("https://www.canalplus.com/live".into()),
            frame: None,
        })
        .expect("a window");
        app.pump();
        let state = app.store().snapshot();
        let tab = state
            .tabs
            .values()
            .next()
            .expect("the window's tab")
            .id
            .clone();
        assert!(super::OWNED_KINDS.contains(&"mediaFault"));
        assert!(
            app.diagnostics()
                .contains("WebKit media faults this session: none")
        );
        app.on_webkit_message(
            &tab,
            fault(
                "https://www.canalplus.com",
                "eme_widevine_refused_not_supported",
            ),
        );
        app.on_webkit_message(&tab, fault("https://mycanal.fr:443", "media_error_decode"));
        app.on_webkit_message(
            &tab,
            fault("https://www.primevideo.com", "key_status_output_restricted"),
        );
        for ignored in [
            fault("http://www.canalplus.com", "media_error_decode"),
            fault("https://canalplus.com.example", "media_error_decode"),
            fault("https://www.canalplus.com", "made_up"),
            fault("https://www.canalplus.com", "key_status_"),
            fault("https://www.canalplus.com", "key_status_usable 00112233"),
            fault("https://www.example.com", "key_status_output_restricted"),
        ] {
            app.on_webkit_message(&tab, ignored);
        }
        let line = app.diagnostics();
        assert!(
            line.contains(
                "WebKit media faults this session: eme_widevine_refused_not_supported 1, key_status_output_restricted 1, media_error_decode 1; sites: canalplus.com 1, mycanal.fr 1, primevideo.com 1"
            ),
            "{line}"
        );
    }
}
