use ardia_state::tabs::Tab;
use gpui::accesskit::Action;
use gpui::{Div, Stateful, prelude::*};

use crate::msg::Msg;
use crate::primitives::a11y::Accessible;
use crate::window::chrome::Chrome;

pub(crate) fn spoken_tab(row: Stateful<Div>, c: &Chrome, tab: &Tab) -> Stateful<Div> {
    let emit = c.emit.clone();
    let id = tab.id.clone();
    let title = crate::sidebar::tab_row::shown_title(c, tab);
    row.a11y_tab(title, c.is_active(&tab.id))
        .on_a11y_action(Action::Click, move |_, window, cx| {
            emit.send(
                Msg::PickTab {
                    tab: id.clone(),
                    toggle: false,
                    range: false,
                },
                window,
                cx,
            );
        })
}
