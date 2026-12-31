use engine::{
    ArmedPanel, EngineProfileId, EngineTabId, EngineWindowId, FileChooserAsk, FilePanelAsk,
    HostPolicy, KeyChord, NewBrowserKind, NewBrowserWindow,
};
use ui::keybindings::PageKeyReach;

use super::{AppPolicy, is_unmodified_escape};

impl HostPolicy for AppPolicy {
    fn new_browser_window(
        &self,
        profile: Option<EngineProfileId>,
        kind: NewBrowserKind,
    ) -> NewBrowserWindow {
        match kind {
            NewBrowserKind::Popup => self
                .coordinator
                .upgrade()
                .filter(|coordinator| coordinator.popups_open_as_tabs())
                .and_then(|coordinator| coordinator.window_for_new_tabs(profile))
                .map_or(NewBrowserWindow::Create, NewBrowserWindow::Use),
            NewBrowserKind::Normal => self
                .coordinator
                .upgrade()
                .and_then(|coordinator| coordinator.window_for_new_browser(profile))
                .map_or(NewBrowserWindow::Create, NewBrowserWindow::Use),
            NewBrowserKind::App | NewBrowserKind::Devtools | NewBrowserKind::Other => {
                NewBrowserWindow::Refuse
            }
        }
    }

    fn is_reserved_key(&self, chord: &KeyChord) -> bool {
        let page_full_screen = self
            .coordinator
            .upgrade()
            .is_some_and(|coordinator| coordinator.focused_page_full_screen());
        if page_full_screen {
            self.page_full_screen_keys.is_reserved_key(chord)
        } else {
            self.keys.is_reserved_key(chord)
        }
    }

    fn pre_handle_key(&self, window: EngineWindowId, event: &engine::KeyEvent) -> bool {
        self.coordinator.upgrade().is_some_and(|coordinator| {
            coordinator.take_mac_safe_mode_key(window, event)
                || coordinator.take_mac_page_key(window, event, PageKeyReach::Reserved)
                || coordinator.take_linux_page_shortcut(window, event)
        })
    }

    fn handle_key(&self, window: EngineWindowId, event: &engine::KeyEvent) -> bool {
        let Some(coordinator) = self.coordinator.upgrade() else {
            return false;
        };
        if is_unmodified_escape(coordinator.backend(), event) {
            return coordinator.handle_unclaimed_escape(window);
        }
        coordinator.run_or_keep_page_key(window, event, PageKeyReach::Unhandled)
    }

    fn window_should_close(&self, window: EngineWindowId) -> bool {
        if let Some(coordinator) = self.coordinator.upgrade() {
            crate::little_handoff::engine_close_asked(&coordinator, window);
            coordinator.engine_window_closing(window);
        }
        true
    }

    fn menu_item_enabled(&self, command: &str, arg: Option<&str>) -> bool {
        self.coordinator
            .upgrade()
            .is_none_or(|coordinator| coordinator.command_enabled(command, arg))
    }

    fn menu_shortcut_enabled(&self, command: &str, arg: Option<&str>) -> bool {
        self.coordinator
            .upgrade()
            .is_none_or(|coordinator| coordinator.menu_shortcut_enabled(command, arg))
    }

    fn armed_file_panel(&self, window: EngineWindowId, ask: &FilePanelAsk) -> ArmedPanel {
        self.coordinator
            .upgrade()
            .map_or(ArmedPanel::NotArmed, |coordinator| {
                coordinator.answer_armed_panel(window, ask)
            })
    }

    fn armed_file_chooser(&self, tab: EngineTabId, ask: &FileChooserAsk) -> ArmedPanel {
        self.coordinator
            .upgrade()
            .map_or(ArmedPanel::NotArmed, |coordinator| {
                coordinator.answer_armed_chooser(tab, ask)
            })
    }

    fn dialog_parent(&self) -> Option<u64> {
        self.coordinator.upgrade()?.front_windows.lock().front()
    }

    fn holds_terminate(&self) -> bool {
        self.coordinator
            .upgrade()
            .is_some_and(|coordinator| coordinator.holds_system_quit())
    }

    fn context_menu_items(
        &self,
        tab: EngineTabId,
        target: &engine::ContextMenuTarget,
    ) -> Vec<engine::ContextMenuItem> {
        self.coordinator
            .upgrade()
            .map(|coordinator| coordinator.context_menu_items_for(tab, target))
            .unwrap_or_default()
    }

    fn swipe_back(&self, tab: EngineTabId, go: bool) -> bool {
        self.coordinator
            .upgrade()
            .is_some_and(|coordinator| coordinator.swipe_back(tab, go))
    }

    fn link_to_copy(&self, tab: EngineTabId, link: &str) -> Option<String> {
        let _ = tab;
        crate::webkit::link_menu::page_menu_link_copy(link)
    }

    fn run_context_menu(
        &self,
        tab: EngineTabId,
        menu: &serde_json::Value,
    ) -> Option<serde_json::Value> {
        if let Some(coordinator) = self.coordinator.upgrade()
            && let Some(state_tab) = coordinator.state_tab(tab)
        {
            coordinator.note_context_menu_point(tab);
            let items = menu
                .get("items")
                .and_then(serde_json::Value::as_array)
                .map_or(0, Vec::len);
            crate::control_events::note_page_menu(
                &coordinator.store().snapshot(),
                &state_tab,
                items,
            );
            let test = std::env::var(crate::control_peer::TEST_ENV).ok();
            let file = crate::menu_test::page_menu_test_file(
                coordinator.config.scratch,
                coordinator.config.data_dir.as_deref(),
                test.as_deref(),
            );
            if let Some((picked, label)) =
                file.and_then(|file| crate::menu_test::page_menu_answer(menu, &file))
            {
                if label == crate::content_blocker::menu_pick::MENU_TITLE {
                    coordinator.post(|me| me.hide_element_menu_picked());
                }
                return Some(picked);
            }
        }
        None
    }
}
