use ardia_state::actions::Action;
use ardia_state::downloads::download_session;
use ardia_state::windows::WindowKind;
use ardia_state::{BrowserState, DownloadId, groups};

use super::{Warning, last_regular_window};

const MIN_WINDOW_TABS: usize = 2;

pub(super) fn is_needed(state: &BrowserState, action: &Action, warning: &Warning) -> bool {
    let settings = &state.settings;
    match action {
        Action::CloseWindow { window } => {
            settings.warn_before_closing_window
                && warning.closing.len() >= MIN_WINDOW_TABS
                && !last_regular_window(state, window)
        }
        Action::CloseTabs { .. } => {
            settings.warn_before_closing_last_tab
                && !warning
                    .window
                    .as_ref()
                    .and_then(|w| state.window(w.as_str()))
                    .is_some_and(|w| {
                        matches!(w.kind, WindowKind::Incognito | WindowKind::LittleArdia)
                    })
        }
        Action::CloseGroup { group } => {
            settings.warn_before_closing_tab_group
                && !groups::root(&state.groups, group.as_str())
                    .and_then(|root| state.group(root.as_str()))
                    .is_some_and(|root| root.pinned)
        }
        _ => settings.warn_before_moving_tabs_to_profile,
    }
}

pub(super) fn downloads_running(state: &BrowserState, action: &Action) -> Vec<DownloadId> {
    let asks_by_hand = matches!(action, Action::CloseWindow { window }
        if state.window(window.as_str()).is_some_and(|w| w.kind == WindowKind::Main));
    if !asks_by_hand {
        return Vec::new();
    }
    let items = state.downloads.items().iter();
    items
        .filter(|d| d.is_active() && download_session(state, d).is_none())
        .map(|d| d.id.clone())
        .collect()
}

pub(super) fn over_downloads(question: Warning, running: Vec<DownloadId>) -> Warning {
    if running.is_empty() {
        return question;
    }
    Warning {
        title: ardia_ui::popovers::prompts::downloads_running(running.len()).into(),
        message: if question.closing.is_empty() {
            "Close this window anyway?".to_owned()
        } else {
            question.message
        },
        confirm: "Close Window".to_owned(),
        suppression: "",
        downloads: running,
        ..question
    }
}
