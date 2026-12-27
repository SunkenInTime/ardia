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

    fn page_may_focus(&self, _: &AppCoordinator, _: &TabId) -> bool {
        true
    }

    fn pointer_from_bottom(&self, _: &AppCoordinator, _: &TabId) -> Option<f64> {
        None
    }

    fn switcher_keys_held(&self, binding: Modifiers, live: gpui::Modifiers) -> bool {
        ardia_ui::sidebar::tab_switcher::keys_held_in(
            ardia_state::shortcuts::Platform::Linux,
            binding,
            &live,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switcher_opens_only_while_the_keyboard_says_its_key_is_down() {
        let ctrl_tab = Modifiers {
            command: true,
            ..Modifiers::NONE
        };
        for (live, held) in [
            (gpui::Modifiers::control(), true),
            (gpui::Modifiers::control_shift(), true),
            (gpui::Modifiers::shift(), false),
            (gpui::Modifiers::none(), false),
        ] {
            assert_eq!(
                NativePopupHostBridge.switcher_keys_held(ctrl_tab, live),
                held,
                "{live:?}"
            );
        }
    }
}
