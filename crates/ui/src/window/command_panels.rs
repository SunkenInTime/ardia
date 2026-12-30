use gpui::{App, Context, Window};
use state::model::TabLayout;
use state::shortcuts::Modifiers;
use state::windows::NewTabTarget;
use state::{GroupId, TabId};

use crate::msg::{FindMsg, Msg, RenameTarget};
use crate::window::browser_window::BrowserWindowView;
use crate::window::overlay_layers::close_extension_popup;

impl BrowserWindowView {
    pub(crate) fn run_command_with_modifiers(
        &mut self,
        id: &str,
        shortcut_modifiers: Option<Modifiers>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panels_replace_the_popup(window, cx, |view, window, cx| {
            view.carry_out_command(id, shortcut_modifiers, window, cx)
        });
    }

    pub(super) fn rename_new_group(
        &mut self,
        made: GroupId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let window_id = self.window_id.as_str();
        if self.state.tab_layout(window_id) != TabLayout::Sidebar
            || !self.state.sidebar_shown(window_id)
        {
            return;
        }
        if self.ui.new_tab_bar_unasked
            && let Some(NewTabTarget::Into(tab)) = &self.panel.new_tab
            && self.panel.typed().is_empty()
            && self
                .state
                .group_of(tab.as_str())
                .is_some_and(|g| g.id == made)
        {
            self.close_panel(window, cx);
        }
        self.handle(Msg::Rename(Some(RenameTarget::Group(made))), window, cx);
    }

    pub(super) fn find_the_selection(
        &mut self,
        tab: TabId,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.confirm_close.is_some()
            || self.host.pin_dialog_open(&self.window_id)
            || self.host.extension_install(&self.window_id).is_some()
            || crate::sidebar::tab_switcher::is_open(self.window_id.as_str())
        {
            return;
        }
        self.panels_replace_the_popup(window, cx, |view, window, cx| {
            view.open_find_on(tab, FindMsg::OpenWith(query), window, cx)
        });
    }

    fn panels_replace_the_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>),
    ) {
        let (finds, before) = (self.open_finds(), self.open_panels(cx));
        run(self, window, cx);
        let after = self.open_panels(cx);
        if self.open_finds().iter().any(|tab| !finds.contains(tab))
            || before
                .iter()
                .zip(after)
                .any(|(before, after)| after && !before)
        {
            close_extension_popup(self.host.as_ref(), &self.window_id);
        }
    }

    fn open_panels(&self, cx: &App) -> [bool; 10] {
        let key = self.window_id.as_str();
        [
            self.ui.menu.is_some(),
            self.ui.rename.is_some(),
            self.confirm_close.is_some(),
            self.people.read(cx).is_open(),
            self.host.pin_dialog_open(&self.window_id),
            crate::bookmarks_bar::holds_keyboard(&self.window_id, cx),
            crate::sidebar::search_tabs::is_open(key),
            crate::sidebar::icon_picker::is_open(key),
            crate::sidebar::tab_switcher::is_open(key),
            crate::onboarding::tour::active_for(&self.window_id, cx),
        ]
    }
}
