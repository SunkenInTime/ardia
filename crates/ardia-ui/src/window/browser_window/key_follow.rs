use ardia_profile::expect::Kind;
use gpui::{Context, Window};

use super::BrowserWindowView;

impl BrowserWindowView {
    pub(super) fn follow_key_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::window_health::refresh(window);
        if window.is_window_active() {
            self.give_focus_back_on_return(window, cx);
            crate::window_health::expect_in(window.window_handle(), Kind::FocusFollow, cx);
        }
    }

    pub(super) fn follow_who_takes_keys(&mut self, window: &mut Window, cx: &Context<Self>) {
        self.keyboard.follow(&self.focus, &self.host, window, cx);
        self.keep_keys_off_an_extension_new_tab(window, cx);
    }
}
