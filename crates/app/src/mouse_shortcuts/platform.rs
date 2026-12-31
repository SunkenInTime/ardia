use std::sync::Weak;

use crate::coordinator::AppCoordinator;
use crate::mouse_shortcuts::COORDINATOR;

pub fn window_number_of(_window: &gpui::Window) -> Option<isize> {
    None
}

pub fn native_number_of(window: &gpui::Window) -> Option<isize> {
    crate::host_window::backend::page_surface(window).map(|surface| surface.raw() as isize)
}

pub fn install(coordinator_ref: Weak<AppCoordinator>) {
    COORDINATOR.bind(coordinator_ref);
}
