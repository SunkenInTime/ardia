use crate::SyncEngine;
use state::actions::{Action, NewTab};

#[cfg(test)]
thread_local! {
    pub(super) static BEFORE_REMOTE_TAB_OPENS: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

pub fn open(
    engine: &SyncEngine,
    window: state::WindowId,
    profile: state::ProfileId,
    device: String,
    url: String,
) -> bool {
    let still_listed = || {
        engine
            .published()
            .view
            .remote_tabs
            .get(&profile)
            .and_then(|list| list.iter().find(|d| d.device_id == device))
            .is_some_and(|d| d.tabs.iter().any(|t| t.url == url))
    };
    if !still_listed() {
        telemetry::counts::count("synced_tab_stale_clicks");
        return false;
    }
    if !super::adapters::tabs::sendable_url(&url) {
        return false;
    }
    let state = engine.host().state();
    let opens_here = |id: &state::WindowId| {
        state.window(id.as_str()).is_some_and(|w| {
            w.profile_id == profile && !w.profile_id.is_incognito() && w.kind.has_tabs()
        })
    };
    let chosen = if state.window(window.as_str()).is_some() {
        Some(&window).filter(|id| opens_here(id))
    } else {
        state
            .main_window_for(Some(&profile))
            .filter(|id| opens_here(id))
    }
    .cloned();
    let Some(window) = chosen else {
        telemetry::counts::count("synced_tab_no_profile_window");
        return false;
    };
    #[cfg(test)]
    if let Some(between) = BEFORE_REMOTE_TAB_OPENS.take() {
        between();
    }
    if !still_listed() {
        telemetry::counts::count("synced_tab_stale_clicks");
        return false;
    }
    match engine.host().dispatch(Action::NewTab {
        window,
        tab: NewTab {
            url: Some(url),
            require_profile: Some(profile),
            ..NewTab::default()
        },
    }) {
        Ok(_) => true,
        Err(state::ActionError::Invalid(NewTab::PROFILE_MOVED)) => {
            telemetry::counts::count("synced_tab_no_profile_window");
            false
        }
        Err(_) => false,
    }
}
