use gpui::AnyElement;
use state::Action;
use state::tabs::Tab;
use state::windows::Popover;

use super::LittleArdiaWindowView;
use crate::host::HostCommand;
use crate::site::render::{PopoverMotion, popover_layer};
use crate::site::seat::PanelColumn;
use crate::site::{SiteAnswer, SiteMsg};
use crate::window::chrome::Chrome;
use crate::window::layout::Rect;

impl LittleArdiaWindowView {
    pub(super) fn blocked_popups_layer(
        &self,
        chrome: &Chrome,
        tab: Option<&Tab>,
        card: Rect,
    ) -> Option<AnyElement> {
        if self.panel.is_open() || !self.blocked_popups_open() {
            return None;
        }
        popover_layer(
            chrome,
            &self.site,
            PanelColumn::whole(card),
            tab?,
            &Popover::BlockedPopups,
            false,
            PopoverMotion {
                exit: 1.0,
                zoom_shift: 0.0,
                toolbar_anchor: None,
                open: true,
            },
        )
    }

    pub(super) fn close_blocked_popups(&self) -> bool {
        let open = self.blocked_popups_open();
        if open {
            self.host.dispatch(Action::SetPopover {
                window: self.window_id.clone(),
                popover: None,
            });
        }
        open
    }

    pub(super) fn close_emptied_blocked_popups(&self) {
        let waiting = self
            .state
            .active_tab(self.window_id.as_str())
            .and_then(|tab| self.host.site_page(&tab.id))
            .is_some_and(|page| !page.popups.is_empty());
        if !waiting {
            self.close_blocked_popups();
        }
    }

    pub(super) fn window_site_msg(&self, msg: SiteMsg) {
        match msg {
            SiteMsg::Answer(tab, answer @ SiteAnswer::Popups(_)) => {
                telemetry::counts::count("little_ardia_blocked_popup_answers");
                self.close_blocked_popups();
                self.host.send(HostCommand::SiteAnswer(tab, answer));
            }
            msg => log::debug!("{msg:?} has no surface in Little Ardia"),
        }
    }

    fn blocked_popups_open(&self) -> bool {
        self.host
            .store()
            .snapshot()
            .window(self.window_id.as_str())
            .is_some_and(|little| little.chrome.popover == Some(Popover::BlockedPopups))
    }
}
