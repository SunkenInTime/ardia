use super::MockUiHost;

#[cfg(feature = "preview")]
#[cfg_attr(target_os = "macos", path = "menus/macos.rs")]
mod platform;
#[cfg(feature = "preview")]
pub(super) use platform::show_popup;

#[derive(Default)]
pub(super) struct Menus {
    pub(super) preview_popups: bool,
    pub(super) menu_pick: Option<Option<String>>,
    pub(super) held_menus: Option<Vec<futures::channel::oneshot::Sender<Option<String>>>>,
    pub(super) native_menu_open: bool,
}

impl MockUiHost {
    #[cfg(feature = "preview")]
    pub fn enable_preview_popups(&self) {
        self.recorded.lock().menus.preview_popups = crate::platform::Platform::current().is_mac();
    }

    pub fn set_menu_pick(&self, pick: Option<Option<String>>) {
        self.recorded.lock().menus.menu_pick = pick;
    }

    #[cfg(test)]
    pub(crate) fn set_arc_themes(&self, themes: Vec<crate::host::ArcThemeChoice>) {
        self.recorded.lock().arc_themes = themes;
    }

    pub fn hold_menus(&self) {
        self.recorded.lock().menus.held_menus = Some(Vec::new());
    }

    pub fn resolve_menu(&self, pick: Option<String>) -> bool {
        let sender = {
            let mut recorded = self.recorded.lock();
            let sender = recorded
                .menus
                .held_menus
                .as_mut()
                .and_then(|held| (!held.is_empty()).then(|| held.remove(0)));
            if recorded
                .menus
                .held_menus
                .as_ref()
                .is_none_or(|held| held.is_empty())
            {
                recorded.menus.native_menu_open = false;
            }
            sender
        };
        if let Some(sender) = sender {
            let _ = sender.send(pick);
            true
        } else {
            false
        }
    }
}
