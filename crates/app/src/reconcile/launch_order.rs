use state::windows::BrowserWindow;
use state::{BrowserState, WindowId};

use super::primary_browser_window;
use crate::coordinator::AppCoordinator;

pub(super) struct LaunchOrder {
    pub(super) front: Option<WindowId>,
    pub(super) front_opens_last: bool,
    holding: bool,
}

impl LaunchOrder {
    pub(super) fn only_window(&self) -> Option<&WindowId> {
        self.front
            .as_ref()
            .filter(|_| self.holding && !self.front_opens_last)
    }

    pub(super) fn opens_last(&self) -> Option<&WindowId> {
        self.front.as_ref().filter(|_| self.front_opens_last)
    }

    pub(super) fn holds_tabs_of(&self, window: &WindowId) -> bool {
        self.front_opens_last && self.front.as_ref() != Some(window)
    }
}

pub(super) fn opening_order<'a>(
    state: &'a BrowserState,
    opens_last: Option<&WindowId>,
) -> Vec<&'a BrowserWindow> {
    let mut windows: Vec<&BrowserWindow> = state
        .window_order
        .iter()
        .filter_map(|id| state.window(id.as_str()))
        .map(|window| window.as_ref())
        .filter(|window| opens_last.is_none() || window.kind.has_tabs())
        .collect();
    windows.sort_by_key(|window| opens_last == Some(&window.id));
    windows
}

impl AppCoordinator {
    pub(super) fn launch_order(&self, state: &BrowserState, holding: bool) -> LaunchOrder {
        let front_opens_last = holding
            && self
                .front_window_opens_last
                .load(std::sync::atomic::Ordering::Acquire);
        let front = if front_opens_last {
            let mut kept = self.front_at_launch.lock();
            if kept
                .as_ref()
                .is_none_or(|window| state.window(window.as_str()).is_none())
            {
                *kept = primary_browser_window(state);
            }
            kept.clone()
        } else {
            primary_browser_window(state)
        };
        LaunchOrder {
            front,
            front_opens_last,
            holding,
        }
    }
}
