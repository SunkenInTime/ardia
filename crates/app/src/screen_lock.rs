use std::sync::Arc;

use gpui::App;
use state::Action;
use state::windows::CommandBarState;
use ui::omnibox::key_loss::{BarKeyLoss, open_bars};

use crate::coordinator::{AppCoordinator, ShellEffect};

pub fn install(cx: &App, coordinator: &Arc<AppCoordinator>) {
    let weak = Arc::downgrade(coordinator);
    crate::platform::observe_screen_lock(cx, move || {
        if let Some(coordinator) = weak.upgrade() {
            coordinator.effect(ShellEffect::ScreenLocked);
        }
    });
}

pub fn locked(coordinator: &AppCoordinator, cx: &mut App) {
    let bars = open_bars(&coordinator.store().snapshot());
    let close = cx.default_global::<BarKeyLoss>().screen_locked(&bars);
    for window in close {
        coordinator.dispatch_quietly(Action::SetCommandBar {
            window,
            state: CommandBarState::default(),
        });
    }
}
