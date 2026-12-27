use std::collections::HashSet;

use ardia_platform::popup::PopupPolicy;
use ardia_platform::{HostWindowHandle, OsKind};
use ardia_state::shortcuts::Modifiers;
use ardia_state::{TabId, WindowId};
use ardia_ui::NativeMenuItem;
use ardia_ui::native_popover::PopoverEvent;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use parking_lot::Mutex;

use super::{MenuAnswer, MenuBounds, PageHold, PopoverPresenter, PopupHostBridge};
use crate::AppCoordinator;
use crate::host_window::fake::DesktopProfile;

pub(super) struct FakePopupHostBridge {
    profile: DesktopProfile,
    pub held: Mutex<HashSet<WindowId>>,
    pub popover: Mutex<Option<(String, UnboundedSender<PopoverEvent>)>>,
}

impl FakePopupHostBridge {
    pub fn new(profile: DesktopProfile) -> Self {
        Self {
            profile,
            held: Mutex::default(),
            popover: Mutex::default(),
        }
    }
}

impl PopupPolicy for FakePopupHostBridge {
    fn os(&self) -> OsKind {
        self.profile.os()
    }

    fn native_popovers(&self) -> bool {
        self.profile == DesktopProfile::MacOs
    }
}

impl PopoverPresenter for FakePopupHostBridge {
    fn prepare_popovers(&self) -> bool {
        self.native_popovers()
    }

    fn show_popover(&self, json: &str) -> Option<UnboundedReceiver<PopoverEvent>> {
        self.close_popover();
        let (sender, receiver) = mpsc::unbounded();
        *self.popover.lock() = Some((json.to_owned(), sender));
        Some(receiver)
    }

    fn update_popover(&self, json: &str) {
        if let Some((shown, _)) = self.popover.lock().as_mut() {
            json.clone_into(shown);
        }
    }

    fn close_popover(&self) {
        if let Some((_, sender)) = self.popover.lock().take() {
            let _ = sender.unbounded_send(PopoverEvent::Closed);
        }
    }
}

impl PopupHostBridge for FakePopupHostBridge {
    fn observe_menus(&self) {}

    fn popup_menu(&self, items: &[NativeMenuItem], _: MenuBounds, answer: MenuAnswer) {
        answer(items.first().map(|item| item.id.clone()));
    }

    fn page_surface(
        &self,
        _: &gpui::Window,
        _: gpui::AnyWindowHandle,
        _: &gpui::App,
    ) -> Option<HostWindowHandle> {
        None
    }

    fn hold_page(&self, _: &AppCoordinator, window: &WindowId, hold: PageHold) {
        let mut held = self.held.lock();
        match hold {
            PageHold::Hold => held.insert(window.clone()),
            PageHold::Release | PageHold::Forget => held.remove(window),
        };
    }

    fn page_may_focus(&self, _: &AppCoordinator, _: &TabId) -> bool {
        true
    }

    fn pointer_from_bottom(&self, _: &AppCoordinator, _: &TabId) -> Option<f64> {
        None
    }

    fn switcher_keys_held(&self, _: Modifiers, _: gpui::Modifiers) -> bool {
        false
    }
}
