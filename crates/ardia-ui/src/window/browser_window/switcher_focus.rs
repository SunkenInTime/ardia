use gpui::{Context, Window};

use super::BrowserWindowView;

impl BrowserWindowView {
    pub(crate) fn take_keyboard_for_switcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::sidebar::tab_switcher::hold_keys_in(
            window.window_handle().window_id(),
            self.window_id.as_str(),
        );
        let viewless = self.host.page_views_never_attach();
        let viewless_page_had_keys = viewless && self.focus.is_focused(window);
        let extension_view = self
            .popup_natives
            .focused_slot(window, cx)
            .filter(|_| viewless)
            .map(|(slot, _)| slot);
        if !self.switcher_took_page_focus {
            self.popup_keys.before_switcher = None;
        }
        if !self.switcher_took_page_focus
            && (self.natives.holds_focus(window, cx)
                || viewless_page_had_keys
                || extension_view.is_some()
                || (self.page_focus.is_some() && self.focus.is_focused(window)))
        {
            self.popup_keys.before_switcher = extension_view;
            self.switcher_took_page_focus = true;
            window.focus(&self.focus, cx);
        }
    }

    pub(super) fn give_focus_back_after_switcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if crate::sidebar::tab_switcher::is_open(self.window_id.as_str()) {
            self.switcher_took_page_focus = true;
            return;
        }
        let unclaimed = self.focus.is_focused(window);
        if unclaimed && self.popup_keys.before_switcher.is_some() && !self.keyboard_is_ours(window)
        {
            return;
        }
        let view = self.popup_keys.before_switcher.take();
        if unclaimed {
            let returned = window.is_window_active()
                && view.is_some_and(|slot| self.popup_natives.focus(&slot, window, cx));
            if !returned {
                self.refocus_page(window, cx);
            }
        }
    }

    pub(super) fn give_focus_back_on_return(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if crate::sidebar::tab_switcher::is_open(self.window_id.as_str()) {
            return;
        }
        if let Some(slot) = self.popup_keys.before_switcher.take()
            && self.focus.is_focused(window)
            && !self.menu_or_prompt_holds_keys(cx)
            && !self.popup_natives.focus(&slot, window, cx)
        {
            self.refocus_page(window, cx);
        }
    }
}
