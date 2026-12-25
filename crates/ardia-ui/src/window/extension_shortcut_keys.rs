use gpui::{Context, KeyDownEvent, NativeKey, Window};

use super::browser_window::BrowserWindowView;

fn can_be_an_extensions(event: &KeyDownEvent, key: NativeKey) -> bool {
    (key.modifiers.control || key.modifiers.alt) && !event.prefer_character_input
}

impl BrowserWindowView {
    pub(crate) fn unused_key_runs_extension(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = gpui::native_key().filter(|key| can_be_an_extensions(event, *key)) else {
            return;
        };
        let window = self.window_id.as_str();
        let shown = match self.state.shown_peek(window) {
            Some(peek) => Some(peek.tab_id.clone()),
            None => self.state.active_tab(window).map(|tab| tab.id.clone()),
        };
        if shown.is_some_and(|tab| self.host.run_extension_shortcut(&tab, key, event.is_held)) {
            cx.stop_propagation();
        }
    }
}
