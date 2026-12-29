use state::{Action, BrowserState, TabId, WindowId};

use crate::host::UiHost;

pub fn window_to_bring_forward(state: &BrowserState, tab: &TabId) -> Option<WindowId> {
    let window = &state.tab(tab.as_str())?.window_id;
    let browser = state
        .window(window.as_str())
        .is_some_and(|w| w.kind.has_tabs());
    (browser && state.focus_order.first() != Some(window)).then(|| window.clone())
}

pub fn bring_forward(host: &dyn UiHost, window: Option<WindowId>) {
    let Some(window) = window else {
        return;
    };
    telemetry::counts::count("tab_switches_to_other_windows");
    host.dispatch(Action::FocusWindow {
        window: window.clone(),
    });
    host.raise_window(window);
}

pub fn switch_to_tab(host: &dyn UiHost, tab: TabId) {
    let window = window_to_bring_forward(&host.store().snapshot(), &tab);
    host.dispatch(Action::ActivateTab { tab });
    bring_forward(host, window);
}
