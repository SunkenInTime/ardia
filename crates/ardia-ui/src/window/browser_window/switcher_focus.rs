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
        let viewless_page_had_keys =
            self.host.page_views_never_attach() && self.focus.is_focused(window);
        if !self.switcher_took_page_focus
            && (self.natives.holds_focus(window, cx)
                || viewless_page_had_keys
                || (self.page_focus.is_some() && self.focus.is_focused(window)))
        {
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
        if self.focus.is_focused(window) {
            self.refocus_page(window, cx);
        }
    }
}
