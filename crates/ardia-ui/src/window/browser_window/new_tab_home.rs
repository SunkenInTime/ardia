use ardia_state::new_tab_extensions::NewTabChoice;
use ardia_state::{Action, GroupId, NewTab, TabId, Topics};
use gpui::{Context, Window};

use super::{BrowserWindowView, Destination};

impl Destination {
    pub(super) fn new_tab(&self) -> NewTab {
        match self {
            Destination::NewTabCommand => NewTab::by_command(),
            _ => NewTab::default(),
        }
    }
}

impl BrowserWindowView {
    pub(crate) fn open_new_tab_home(
        &self,
        home: &NewTabChoice,
        tab: NewTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TabId> {
        let active = || {
            self.host
                .store()
                .snapshot()
                .active_tab(self.window_id.as_str())
                .map(|t| t.id.clone())
        };
        let before = active();
        self.host.dispatch(Action::NewTab {
            window: self.window_id.clone(),
            tab: NewTab {
                url: home.url.clone(),
                ..tab
            },
        });
        let tab = active().filter(|id| Some(id) != before.as_ref())?;
        self.host.opened_new_tab_home(&tab, home);
        if !self.chrome_free_for_page(window, cx) {
            window.focus(&self.focus, cx);
        }
        Some(tab)
    }

    pub(super) fn new_tab_in_group(
        &mut self,
        group: GroupId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let home = self.host.new_tab_home(&self.window_id);
        if let Some(tab) = self.open_new_tab_home(&home, NewTab::default(), window, cx) {
            self.host.dispatch(Action::AddToGroup {
                group,
                tabs: vec![tab.clone()],
            });
            if home.waits {
                self.host.settle_new_tab_home(&self.window_id, &tab);
            }
        }
        self.on_store(Topics::ALL, window, cx);
    }
}
