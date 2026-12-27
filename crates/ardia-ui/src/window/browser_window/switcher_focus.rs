use gpui::{Context, Window};

use super::{BrowserWindowView, Msg};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SwitcherRelease {
    #[default]
    None,
    AfterQueuedKeys,
}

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

    pub(crate) fn commit_switcher_opened_after_release(
        &mut self,
        can_track_release: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = self.switcher_modifiers;
        let held = can_track_release
            && (modifiers.control || modifiers.command || modifiers.option)
            && self
                .host
                .switcher_keys_held(modifiers, window.live_modifiers());
        self.switcher_release = SwitcherRelease::None;
        !held && self.commit_switcher_unless_keys_wait(window, cx)
    }

    pub(super) fn switcher_modifiers_changed(
        &mut self,
        pressed: gpui::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = crate::sidebar::tab_switcher::keys_held_in(
            crate::platform::current(cx),
            self.switcher_modifiers,
            &pressed,
        );
        if held || !crate::sidebar::tab_switcher::is_open(self.window_id.as_str()) {
            return;
        }
        self.commit_switcher_unless_keys_wait(window, cx);
    }

    pub(super) fn commit_switcher_after_queued_keys(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.host.switcher_keys_queued() {
            return;
        }
        if std::mem::take(&mut self.switcher_release) == SwitcherRelease::AfterQueuedKeys
            && !self.removed
            && crate::sidebar::tab_switcher::is_open(self.window_id.as_str())
            && !self
                .host
                .switcher_keys_held(self.switcher_modifiers, window.live_modifiers())
        {
            self.commit_switcher_unless_keys_wait(window, cx);
        }
    }

    fn commit_switcher_unless_keys_wait(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.host.switcher_keys_queued() {
            self.switcher_release = SwitcherRelease::AfterQueuedKeys;
            return false;
        }
        self.handle(
            Msg::command(crate::sidebar::tab_switcher::COMMIT_ID),
            window,
            cx,
        );
        true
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
