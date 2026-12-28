use super::{BrowserWindowView, CommandPanel, Context, Subscription, TabId, Window};
use crate::omnibox::{IndexReady, PanelKey};
use crate::primitives::text_input::InputEvent;

fn search_placeholder(host: &dyn crate::host::UiHost, private: bool) -> &'static str {
    let asks = !private
        && host
            .plugin_detail("ai")
            .is_some_and(|plugin| plugin.official && plugin.active);
    if asks {
        crate::i18n::t("Search or Ask a Question")
    } else {
        crate::i18n::t("Search or enter address")
    }
}

impl BrowserWindowView {
    pub(crate) fn sync_split_placeholder(&mut self, cx: &mut Context<Self>) {
        if self.split_empty.panes.is_empty() {
            return;
        }
        let private = crate::pages::links::private_window(&self.state, &self.window_id);
        let placeholder = search_placeholder(self.host.as_ref(), private);
        for pane in self.split_empty.panes.values_mut() {
            if pane.panel.fixed_placeholder != Some(placeholder) {
                pane.panel.fixed_placeholder = Some(placeholder);
                pane.panel
                    .input
                    .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
            }
        }
    }

    pub(super) fn subscribe_split_index(
        tab: TabId,
        panel: &CommandPanel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            &panel.input,
            window,
            move |this, _, _: &IndexReady, window, cx| {
                let Some(pane) = this.split_empty.panes.get_mut(&tab) else {
                    return;
                };
                let Some(keys) = pane.panel.resume_index(&this.state, &this.window_id, cx) else {
                    return;
                };
                for key in keys {
                    match key {
                        PanelKey::Enter { .. } => this.split_empty_go(&tab, window, cx),
                        PanelKey::Previous => this.split_empty_move(&tab, -1),
                        _ => this.split_empty_move(&tab, 1),
                    }
                }
                cx.notify();
            },
        )
    }

    pub(super) fn on_split_empty_input(
        &mut self,
        tab: TabId,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = match event {
            InputEvent::Up => Some(PanelKey::Previous),
            InputEvent::Down | InputEvent::Tab => Some(PanelKey::Next),
            InputEvent::Submit(_) => Some(PanelKey::Enter {
                meta: false,
                alt: false,
                shift: false,
                ctrl: false,
            }),
            _ => None,
        };
        if let Some(key) = key
            && self
                .split_empty
                .panes
                .get_mut(&tab)
                .is_some_and(|pane| pane.panel.queue_key(key))
        {
            return;
        }
        match event {
            InputEvent::Changed { edit } => {
                let state = std::sync::Arc::clone(&self.state);
                let window_id = self.window_id.clone();
                let host = std::sync::Arc::clone(&self.host);
                if let Some(pane) = self.split_empty.panes.get_mut(&tab) {
                    pane.selected = None;
                    pane.picked = None;
                    pane.text = pane.panel.input.read(cx).text().to_owned();
                    pane.panel.providers = crate::omnibox::provider_queries::discover_providers(
                        host.as_ref(),
                        &state,
                        &window_id,
                    );
                    pane.panel
                        .refresh(&state, &window_id, *edit, ardia_state::store::now_ms(), cx);
                    let profile =
                        crate::omnibox::provider_queries::window_profile(&state, &window_id);
                    let pane_tab = tab.clone();
                    crate::omnibox::provider_queries::query_providers(
                        &host,
                        profile,
                        &mut pane.panel,
                        window,
                        cx,
                        move |this: &mut Self, answer, _, cx| {
                            let state = std::sync::Arc::clone(&this.state);
                            let window_id = this.window_id.clone();
                            if let Some(pane) = this.split_empty.panes.get_mut(&pane_tab) {
                                let _ = pane.panel.take_provider_rows(
                                    answer,
                                    &state,
                                    &window_id,
                                    ardia_state::store::now_ms(),
                                    cx,
                                );
                            }
                            cx.notify();
                        },
                    );
                }
            }
            InputEvent::Submit(_) => self.split_empty_go(&tab, window, cx),
            InputEvent::Up => self.split_empty_move(&tab, -1),
            InputEvent::Down | InputEvent::Tab => self.split_empty_move(&tab, 1),
            InputEvent::Cancel => self.split_empty_escape(&tab, window.last_key_down_held(), cx),
        }
        cx.notify();
    }
}
