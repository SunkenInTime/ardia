use super::*;

impl AppCoordinator {
    pub(super) fn committed_documents(&self, tab: &TabId, request: &Pending) -> Option<i32> {
        let engine_tab = self.asking_page(tab, request)?;
        let info = self.engine()?.tab_info(engine_tab).ok()?;
        Some(info.committed_document_count)
    }

    pub(super) fn request_still_open(
        &self,
        tab: &TabId,
        request: &Pending,
        documents: Option<i32>,
    ) -> bool {
        if self.committed_documents(tab, request) != documents {
            return false;
        }
        if request.popup.is_some() && self.store.snapshot().tab(tab.as_str()).is_none() {
            return false;
        }
        let shown_url = match request.popup {
            Some(popup) => self
                .engine()
                .and_then(|engine| engine.tab_info(popup).ok())
                .map(|info| info.url),
            None => self
                .store
                .snapshot()
                .tab(tab.as_str())
                .map(|shown| shown.url.clone()),
        };
        let on_request_page = shown_url
            .is_some_and(|url| without_fragment(&url) == without_fragment(&request.page_url));
        on_request_page
            && (request.frame.is_empty()
                || self.frame_alive(self.asking_page(tab, request), &request.frame))
    }

    pub(super) fn frame_alive(&self, engine_tab: Option<EngineTabId>, frame: &str) -> bool {
        let (Some(engine_tab), Some(engine)) = (engine_tab, self.engine()) else {
            return false;
        };
        engine
            .tab_action(
                engine_tab,
                TabAction::HasLiveFrame {
                    frame: frame.to_owned(),
                },
            )
            .unwrap_or(false)
    }

    pub(super) fn pick_natively(
        &self,
        tab: TabId,
        request: Pending,
        window: bool,
        share_audio: bool,
    ) {
        let Some(engine) = self.engine().filter(|_| !request.webkit) else {
            self.answer_with(&tab, request, None, false, None);
            return;
        };
        let consent = crate::counted::token();
        let documents = self.committed_documents(&tab, &request);
        let asking = self.asking_page(&tab, &request);
        if let Some(page) = asking {
            self.bridge
                .lock()
                .share
                .native_picks
                .insert(page, request.view.id.clone());
        }
        let reply = engine.pick_native_display_source(window);
        self.signal.emit(HostTopics::PAGE);
        let me = self.weak();
        self.spawn(async move {
            let picked = reply.await.ok().flatten();
            let Some(me) = me.upgrade() else {
                if let Some(source_id) = picked {
                    let _ = engine.global(GlobalCommand::CloseNativeDisplaySource { source_id });
                }
                return;
            };
            let current = asking.is_some_and(|page| me.settle_native_pick(page, &request.view.id));
            if !current || !me.request_still_open(&tab, &request, documents) {
                if let Some(source_id) = picked {
                    let _ = engine.global(GlobalCommand::CloseNativeDisplaySource { source_id });
                }
                me.answer_with(&tab, request, None, false, None);
                return;
            }
            if picked.is_some() {
                telemetry::counts::add_for(
                    consent.as_ref(),
                    if window {
                        "shares_picked_window"
                    } else {
                        "shares_picked_screen"
                    },
                    1,
                );
                if request.view.controller {
                    telemetry::counts::add_for(
                        consent.as_ref(),
                        "shares_with_capture_controller",
                        1,
                    );
                }
            }
            let granted = me.answer_with(&tab, request, picked.clone(), share_audio, None);
            if let (false, Some(source_id)) = (granted, picked) {
                let _ = engine.global(GlobalCommand::CloseNativeDisplaySource { source_id });
            }
        });
    }

    pub(super) fn settle_native_pick(&self, page: EngineTabId, request: &str) -> bool {
        let mut bridge = self.bridge.lock();
        let current = bridge
            .share
            .native_picks
            .get(&page)
            .is_some_and(|held| held == request);
        if current {
            bridge.share.native_picks.remove(&page);
        }
        current
    }
}
