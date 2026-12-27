use ardia_state::omnibox::readable::readable_url;
use gpui::App;

use super::CommandPanel;

impl CommandPanel {
    pub(super) fn asked_text(&self) -> &str {
        let untouched = !self.edited && self.scope.is_none() && !self.initial_text.is_empty();
        if untouched && self.typed == readable_url(&self.initial_text) {
            &self.initial_text
        } else {
            &self.typed
        }
    }

    pub fn copies_page_url(&self, page_url: Option<&str>, cx: &App) -> bool {
        let input = self.input.read(cx);
        self.open
            && !self.variant.hero()
            && self.new_tab.is_none()
            && !self.initial_text.is_empty()
            && page_url == Some(self.initial_text.as_str())
            && input.text() == readable_url(&self.initial_text)
            && input.selection() == (0..input.text().len())
    }
}
