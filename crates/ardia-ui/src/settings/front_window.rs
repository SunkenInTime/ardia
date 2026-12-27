use ardia_state::model::TabLayout;
use ardia_state::{BrowserState, WindowId};

fn window_shown_by_settings(state: &BrowserState) -> Option<&WindowId> {
    state
        .focus_order
        .iter()
        .chain(state.window_order.iter())
        .find(|id| {
            state
                .windows
                .get(*id)
                .is_some_and(|window| window.kind.shows_sidebar())
        })
}

pub fn shown_tab_layout(state: &BrowserState) -> TabLayout {
    window_shown_by_settings(state).map_or(state.settings.tab_layout, |window| {
        state.tab_layout(window.as_str())
    })
}

pub fn shown_auto_hide_tabs(state: &BrowserState) -> bool {
    window_shown_by_settings(state).map_or(state.settings.auto_hide_tabs, |window| {
        state.auto_hides_tabs(window.as_str())
    })
}
