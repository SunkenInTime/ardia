use ardia_platform::HostWindowHandle;
use ardia_state::shortcuts::Modifiers;
use ardia_state::{TabId, WindowId};
use ardia_ui::NativeMenuItem;

use crate::AppCoordinator;
use crate::popup_host::{MenuAnswer, MenuBounds, NativePopupHostBridge, PageHold, PopupHostBridge};

impl PopupHostBridge for NativePopupHostBridge {
    fn observe_menus(&self) {}

    fn popup_menu(&self, _: &[NativeMenuItem], _: MenuBounds, answer: MenuAnswer) {
        answer(None);
    }

    fn page_surface(
        &self,
        window: &gpui::Window,
        _: gpui::AnyWindowHandle,
        _: &gpui::App,
    ) -> Option<HostWindowHandle> {
        crate::host_window::backend::page_surface(window)
    }

    fn hold_page(&self, _: &AppCoordinator, _: &WindowId, _: PageHold) {}

    fn pointer_from_bottom(&self, _: &AppCoordinator, _: &TabId) -> Option<f64> {
        None
    }

    fn switcher_keys_held(&self, _: Modifiers) -> bool {
        true
    }
}
