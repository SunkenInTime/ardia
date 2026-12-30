use state::commands::Command;
use state::{BrowserState, WindowId};

use crate::coordinator::AppCoordinator;
use crate::menu_marks::MenuMarks;

enum MenuInput {
    Item,
    Shortcut,
}

impl AppCoordinator {
    pub fn command_enabled(&self, command: &str, arg: Option<&str>) -> bool {
        let state = self.shown_state();
        let window = self.command_window(&state);
        let marks = self.menu_marks(&state);
        self.command_enabled_in(&state, window.as_ref(), &marks, command, arg)
    }

    pub(super) fn menu_shortcut_enabled(&self, command: &str, arg: Option<&str>) -> bool {
        let state = self.shown_state();
        let window = self.command_window(&state);
        let marks = self.menu_marks(&state);
        self.validate_menu_command(
            &state,
            window.as_ref(),
            &marks,
            command,
            arg,
            MenuInput::Shortcut,
        )
    }

    pub(crate) fn command_enabled_in(
        &self,
        state: &BrowserState,
        window: Option<&WindowId>,
        marks: &MenuMarks,
        command: &str,
        arg: Option<&str>,
    ) -> bool {
        self.validate_menu_command(state, window, marks, command, arg, MenuInput::Item)
    }

    fn validate_menu_command(
        &self,
        state: &BrowserState,
        window: Option<&WindowId>,
        marks: &MenuMarks,
        command: &str,
        arg: Option<&str>,
        input: MenuInput,
    ) -> bool {
        let peek = window
            .and_then(|w| state.shown_peek(w.as_str()))
            .and_then(|card| state.tab(card.tab_id.as_str()))
            .filter(|_| Command::from_key(command).is_some_and(|c| c.acts_on_peek()));
        let tab = peek.or_else(|| window.and_then(|w| state.active_tab(w.as_str())));
        if crate::app_commands::is_settings_menu_command(command, arg) && self.settings_is_key() {
            return true;
        }
        if marks.is_disabled(command, arg) {
            return false;
        }
        match command {
            "noop" => false,
            "addFolderToSidebar" | "restoreArcFolders" => window
                .and_then(|id| state.window(id.as_str()))
                .is_some_and(|window| window.kind.shows_sidebar()),
            "togglePin" if arg == Some("tile") => {
                tab.is_some_and(|t| t.pin.as_ref().is_some_and(|pin| !pin.is_tile()))
            }
            "reopenClosedTab" => state.newest_closed(window).is_some(),
            "reopenClosedWindow" => {
                crate::menu_bridge::newest_closed_window_in(state, window).is_some()
            }
            "clearRecentlyClosed" => {
                !state::closed::recently_closed_to_clear(state, window).is_empty()
            }
            "closeTab" | "duplicateTab" | "togglePin" | "togglePinnedRow" | "reload"
            | "forceReload" | "stop" | "toggleMute" | "findInPage" | "devTools"
            | "toggleDevTools" => tab.is_some(),
            "copyUrl"
            | "copyUrlAsMarkdown"
            | "share"
            | "zoomIn"
            | "zoomOut"
            | "zoomReset"
            | "viewSource"
            | "print"
            | "printWithSystemDialog"
            | "savePage" => tab.is_some_and(|t| {
                matches!(input, MenuInput::Shortcut)
                    || Command::from_key(command)
                        .is_some_and(|cmd| ui::omnibox::page_commands::runs_on(cmd, &t.url))
            }),
            "installPageAsApp" => tab.is_some_and(|t| {
                !t.profile_id.is_incognito()
                    && self.internal_page_of(&t.id).is_none()
                    && (t.url.starts_with("http://") || t.url.starts_with("https://"))
            }),
            "openInApp" => tab.is_some_and(|t| {
                !t.profile_id.is_incognito() && self.shown_installed_app(&t.id).is_some()
            }),
            "capture" | "captureVisiblePage" => tab.is_some_and(|t| {
                crate::capture::captures_frames(&t.url) && self.engine_tab(&t.id).is_some()
            }),
            "captureFullPage" => tab.is_some_and(|t| {
                crate::capture::captures_page(&t.url) && self.engine_tab(&t.id).is_some()
            }),
            "back" => {
                tab.is_some_and(|t| ui::content::nav_buttons::history_of(state, t, self).back)
            }
            "forward" => tab.is_some_and(|t| t.live.can_go_forward),
            "returnToPinnedUrl" => tab.is_some_and(|t| state::actions::left_home(t)),
            "toggleReader" => tab.is_some_and(|t| {
                let reader = self.reader_status_of(&t.id);
                reader.active || reader.available
            }),
            "closeTabGroup" => tab.is_some_and(|t| state.group_of(t.id.as_str()).is_some()),
            "switchProfile" => arg.is_some_and(|profile| state.profile(profile).is_some()),
            "nextProfile" | "previousProfile" => state.profile_order.len() > 1,
            "findNext" | "findPrevious" => tab.is_some_and(|t| !t.live.find.query.is_empty()),
            "togglePageEngine" => {
                tab.is_some_and(|t| state::engines::switchable_engine(&state.settings, &t.url))
            }
            "toggleAdaptiveDarkModeForSite" => tab.is_some_and(|t| {
                ui::site::model::adaptive_dark_offered(state, t, state.app_dark(self.system_dark()))
            }),
            _ => true,
        }
    }
}
