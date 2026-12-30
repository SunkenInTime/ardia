use engine::{EngineBackend, EngineEvent, EngineTabId};
use state::TabId;
use state::new_tab_extensions::same_page_address;
use state::tabs::{BLANK_ADDRESS, is_blank_address};

use crate::coordinator::AppCoordinator;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OpenedHere {
    pub(crate) page: EngineTabId,
    pub(crate) stopped_at: Option<String>,
}

const fn documents_before_first_page(backend: EngineBackend) -> i32 {
    match backend {
        EngineBackend::Linux | EngineBackend::Windows => 1,
        EngineBackend::Mac | EngineBackend::Mock => 0,
    }
}

impl AppCoordinator {
    pub(crate) fn note_page_opened_here(&self, tab: &TabId, page: EngineTabId) {
        self.bridge.lock().runtime_mut(tab).engine.opened_here = Some(OpenedHere {
            page,
            stopped_at: None,
        });
    }

    pub(crate) fn remember_first_load(&self, tab: &TabId) {
        let address = self.store().read(|state| {
            let listed = state.tab(tab.as_str())?;
            Some(
                listed
                    .live
                    .navigation
                    .as_ref()
                    .unwrap_or(&listed.url)
                    .clone(),
            )
        });
        if let Some(address) = address.filter(|address| !is_blank_address(address))
            && let Some(page) = self.engine_tab(tab)
            && self.shows_only_its_first_blank(page)
        {
            self.set_stopped_address(tab, page, Some(address));
        }
    }

    pub(crate) fn keep_stopped_address(&self, event: EngineEvent) -> EngineEvent {
        let EngineEvent::UrlChanged { tab: page, url } = &event else {
            return event;
        };
        let page = *page;
        let Some((tab, address)) = self
            .state_tab(page)
            .and_then(|tab| self.stopped_address(&tab, page).map(|at| (tab, at)))
        else {
            return event;
        };
        if is_blank_address(url) && self.shows_only_its_first_blank(page) {
            return EngineEvent::UrlChanged {
                tab: page,
                url: address,
            };
        }
        if !same_page_address(url, &address) {
            self.set_stopped_address(&tab, page, None);
        }
        event
    }

    pub(crate) fn stopped_load_to_retry(&self, tab: &TabId, page: EngineTabId) -> Option<String> {
        let address = self.stopped_address(tab, page)?;
        self.shows_only_its_first_blank(page)
            .then(|| crate::reconcile::engine_restore_url(&address))
            .filter(|target| !target.is_empty())
    }

    fn shows_only_its_first_blank(&self, page: EngineTabId) -> bool {
        let Some(engine) = self.engine() else {
            return false;
        };
        let before_first_page = documents_before_first_page(engine.backend());
        engine.tab_info(page).is_ok_and(|info| {
            !info.can_go_back
                && match info.committed_document_count - before_first_page {
                    ..=0 => is_blank_address(&info.committed_url),
                    1 => info.committed_url == BLANK_ADDRESS,
                    _ => false,
                }
        })
    }

    fn stopped_address(&self, tab: &TabId, page: EngineTabId) -> Option<String> {
        let bridge = self.bridge.lock();
        let opened = bridge.runtime(tab).engine.opened_here.as_ref()?;
        opened.stopped_at.clone().filter(|_| opened.page == page)
    }

    fn set_stopped_address(&self, tab: &TabId, page: EngineTabId, address: Option<String>) {
        if let Some(opened) = &mut self.bridge.lock().runtime_mut(tab).engine.opened_here
            && opened.page == page
        {
            opened.stopped_at = address;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use engine::mock::{MockBrowserEngine, MockCall};
    use engine::{EngineBackend, EngineEvent, EngineTabId, TabCommand};
    use state::model::TabPin;
    use state::{Action, TabId};
    use ui::HostCommand;
    use ui::host::UiHost;

    use crate::coordinator::AppCoordinator;
    use crate::coordinator::tests::plain_app_on;

    const SITE: &str = "https://slow.example/inbox";

    #[derive(Clone, Copy, Debug)]
    struct Blank {
        backend: EngineBackend,
        documents: usize,
        url: &'static str,
    }

    const fn blank(backend: EngineBackend, documents: usize, url: &'static str) -> Blank {
        Blank {
            backend,
            documents,
            url,
        }
    }

    const FIRST_BLANKS: [Blank; 6] = [
        blank(EngineBackend::Mac, 0, ""),
        blank(EngineBackend::Mac, 1, "about:blank"),
        blank(EngineBackend::Linux, 1, ""),
        blank(EngineBackend::Linux, 2, "about:blank"),
        blank(EngineBackend::Windows, 1, ""),
        blank(EngineBackend::Windows, 2, "about:blank"),
    ];

    struct Loading {
        app: Arc<AppCoordinator>,
        mock: Arc<MockBrowserEngine>,
        tab: TabId,
        page: EngineTabId,
        blank: Blank,
    }

    impl Loading {
        fn first_page(blank: Blank) -> Self {
            let (app, mock) = plain_app_on(blank.backend);
            Self::first_page_in(app, mock, blank)
        }

        fn first_page_in(
            app: Arc<AppCoordinator>,
            mock: Arc<MockBrowserEngine>,
            blank: Blank,
        ) -> Self {
            let tab = app.active_tab().expect("active tab");
            let page = app.engine_tab(&tab).expect("bound tab");
            mock.set_pending_page(page, SITE, true).unwrap();
            for _ in 0..blank.documents {
                mock.set_committed_page(page, blank.url).unwrap();
            }
            let loading = Self {
                app,
                mock,
                tab,
                page,
                blank,
            };
            loading.report(SITE);
            loading.mock.take_calls();
            loading
        }

        fn report(&self, url: &str) {
            self.mock.emit(EngineEvent::UrlChanged {
                tab: self.page,
                url: url.into(),
            });
            self.app.pump();
        }

        fn request_stop(&self) {
            self.app.send(HostCommand::StopLoading(self.tab.clone()));
            self.mock.set_awaiting_first_document(self.page, false);
        }

        fn stop(&self) {
            self.request_stop();
            self.report(self.blank.url);
        }

        fn reload(&self) {
            self.app.send(HostCommand::Reload(self.tab.clone(), false));
            self.app.pump();
        }

        fn url(&self) -> String {
            self.app.store().snapshot().tabs[&self.tab].url.clone()
        }

        fn loads(&self) -> Vec<String> {
            self.mock
                .take_calls()
                .into_iter()
                .filter_map(|call| match call {
                    MockCall::Tab(page, TabCommand::LoadUrl { url, .. }) if page == self.page => {
                        Some(url)
                    }
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn stopping_a_first_load_keeps_the_address_and_reload_tries_it_again() {
        let _scope = crate::control_scope::ControlScope::isolated();
        for blank in FIRST_BLANKS {
            for pin in [None, Some(TabPin::Row), Some(TabPin::TILE)] {
                let loading = Loading::first_page(blank);
                loading
                    .app
                    .dispatch_action(Action::SetPin {
                        tab: loading.tab.clone(),
                        pin: pin.clone(),
                    })
                    .unwrap();
                loading.app.pump();
                loading.stop();
                loading.report(blank.url);
                assert_eq!(loading.url(), SITE, "{blank:?} {pin:?}");
                loading.mock.take_calls();

                loading.reload();
                assert_eq!(loading.loads(), [SITE], "{blank:?} {pin:?}");
                assert_eq!(loading.url(), SITE);

                loading.reload();
                assert!(loading.loads().is_empty(), "a loaded page reloads itself");
            }
        }
    }

    #[test]
    fn a_first_load_abort_keeps_the_retry_address_until_a_redirect_takes_over() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let target = "https://destination.example/";
        for blank in FIRST_BLANKS {
            for abort_at in 0..=2 {
                let loading = Loading::first_page(blank);
                let tab = loading.page;
                loading.request_stop();
                let abort = || {
                    loading.mock.emit(EngineEvent::LoadFailed {
                        tab,
                        url: SITE.into(),
                        code: -3,
                        description: "ERR_ABORTED".into(),
                    });
                };
                let show = |url: &str, title: &str| {
                    loading.mock.emit(EngineEvent::UrlChanged {
                        tab,
                        url: url.into(),
                    });
                    loading.mock.emit(EngineEvent::ShownTitleChanged {
                        tab,
                        url: url.into(),
                        title: title.into(),
                    });
                    loading.app.pump();
                };
                if abort_at == 0 {
                    abort();
                }
                show(blank.url, "about:blank");
                let state = loading.app.store().snapshot();
                let page = &state.tabs[&loading.tab];
                assert_eq!(page.url, SITE, "{blank:?} {abort_at}");
                assert_ne!(page.title, "about:blank");
                assert!(!page.live.loading);
                let retry = || loading.app.stopped_load_to_retry(&loading.tab, tab);
                assert_eq!(retry().as_deref(), Some(SITE));

                if abort_at == 1 {
                    abort();
                }
                loading.mock.set_committed_page(tab, target).unwrap();
                show(target, "Destination");
                if abort_at == 2 {
                    abort();
                    loading.app.pump();
                }
                let state = loading.app.store().snapshot();
                let page = &state.tabs[&loading.tab];
                assert_eq!(page.url, target, "{blank:?} {abort_at}");
                assert_eq!(page.title, "Destination");
                assert!(!page.live.loading);
                assert_eq!(retry(), None);
            }
        }
    }

    #[test]
    fn a_stopped_load_is_never_reported_as_a_visit() {
        let _scope = crate::control_scope::ControlScope::isolated();
        const WATCHER: u64 = 13_183;
        for blank in FIRST_BLANKS {
            let (app, mock) = plain_app_on(blank.backend);
            crate::control_events::connected(
                WATCHER,
                Arc::new(parking_lot::Mutex::new(Box::new(std::io::sink()))),
            );
            app.control_subscribe(WATCHER, &serde_json::json!({"events": ["tab.navigated"]}))
                .expect("subscribed");
            let loading = Loading::first_page_in(app, mock, blank);
            loading.stop();
            assert_eq!(loading.url(), SITE, "{blank:?}");
            let reported = crate::control_events::tests::last_reported_url(&loading.tab);
            crate::control_events::closed(WATCHER);
            assert_ne!(reported.as_deref(), Some(SITE), "{blank:?}");
        }
    }

    #[test]
    fn a_page_made_tab_never_keeps_an_address_over_a_blank_its_opener_can_script() {
        let _scope = crate::control_scope::ControlScope::isolated();
        for blank in FIRST_BLANKS {
            let loading = Loading::first_page(blank);
            loading.app.unbind_tab(&loading.tab);
            let window = loading.app.store().snapshot().tabs[&loading.tab]
                .window_id
                .clone();
            loading.app.bind_tab(&loading.tab, loading.page, &window);
            loading.stop();
            assert_ne!(loading.url(), SITE, "{blank:?}");
            loading.mock.take_calls();
            loading.reload();
            assert!(loading.loads().is_empty(), "{blank:?}");
        }
    }

    #[test]
    fn reload_without_a_stop_asks_for_the_loading_address_again() {
        let _scope = crate::control_scope::ControlScope::isolated();
        for blank in FIRST_BLANKS {
            let loading = Loading::first_page(blank);
            loading.reload();
            assert_eq!(loading.loads(), [SITE], "{blank:?}");
            assert_eq!(loading.url(), SITE, "{blank:?}");
        }
    }

    #[test]
    fn a_blank_page_that_commits_after_the_stop_or_a_newer_load_replaces_the_address() {
        let _scope = crate::control_scope::ControlScope::isolated();
        for blank in FIRST_BLANKS {
            let committed = Loading::first_page(blank);
            committed.stop();
            for url in [SITE, "about:blank"] {
                committed
                    .mock
                    .set_committed_page(committed.page, url)
                    .unwrap();
            }
            committed.report("about:blank");
            assert_eq!(committed.url(), "about:blank", "{blank:?}");

            let newer = Loading::first_page(blank);
            newer.stop();
            newer.report("https://newer.example/");
            newer.report(blank.url);
            assert_eq!(newer.url(), blank.url, "{blank:?}");
        }
    }

    #[test]
    fn a_blank_report_nobody_stopped_still_replaces_the_address() {
        let _scope = crate::control_scope::ControlScope::isolated();
        for blank in FIRST_BLANKS {
            let loading = Loading::first_page(blank);
            loading.report("about:blank");
            assert_eq!(loading.url(), "about:blank", "{blank:?}");
        }
    }
}
