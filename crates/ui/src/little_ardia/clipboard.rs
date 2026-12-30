use std::time::Duration;

use crate::primitives::text_input::copy_text;
use gpui::{Context, Window};
use state::{Action, TabId};

use super::LittleArdiaWindowView;

const COPIED_TIMEOUT: Duration = Duration::from_millis(1400);

impl LittleArdiaWindowView {
    pub(super) fn copy_tab_url(
        &mut self,
        tab: &TabId,
        markdown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = self
            .state
            .active_tab(self.window_id.as_str())
            .filter(|page| &page.id == tab)
        {
            if markdown {
                if let Some(text) = crate::popovers::menu_items::link_text(&[page], true) {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                }
            } else {
                self.copy_url(false, window, cx);
            }
        }
    }

    pub(super) fn copy_url(
        &mut self,
        show_indicator: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.state.active_tab(self.window_id.as_str()).cloned() else {
            return;
        };
        let Some(text) = crate::popovers::menu_items::link_text(&[tab.as_ref()], false) else {
            return;
        };
        copy_text(text, self, window, cx, move |view, _, cx| {
            telemetry::counts::count("url_copies");
            telemetry::counts::count("little_ardia_url_copies");
            if state::omnibox::url::clean_url(&tab.url) != tab.url {
                telemetry::counts::count("url_copies_cleaned");
            }
            let message = crate::popovers::menu_items::copied_link_message(&tab.url);
            if !view
                .host
                .toast_copied_url(tab.id.clone(), message.to_owned())
            {
                view.host.dispatch(Action::PushToast {
                    window: view.window_id.clone(),
                    toast: crate::popovers::toast::copied(
                        message,
                        crate::sidebar::motion_clock::now_ms(),
                    ),
                });
            }
            if show_indicator
                && view
                    .state
                    .active_tab(view.window_id.as_str())
                    .is_some_and(|page| page.id == tab.id)
            {
                view.show_copy_indicator(cx);
            }
        });
    }

    fn show_copy_indicator(&mut self, cx: &mut Context<Self>) {
        self.copied = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_TIMEOUT).await;
            let _ = this.update(cx, |view, cx| {
                view.copied = None;
                cx.notify();
            });
        }));
        cx.notify();
    }
}
