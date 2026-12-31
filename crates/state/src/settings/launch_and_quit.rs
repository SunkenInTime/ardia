use super::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnLaunch {
    KeepWindowsAndTabs,
    KeepTabsUnloaded,
    StartFresh,
}

impl Settings {
    pub const fn on_launch(&self) -> OnLaunch {
        match (self.restore_session, self.restore_tabs_unloaded) {
            (false, _) => OnLaunch::StartFresh,
            (true, true) => OnLaunch::KeepTabsUnloaded,
            (true, false) => OnLaunch::KeepWindowsAndTabs,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuitShortcut {
    QuitAtOnce,
    ShowDialog,
    PressTwice,
}

impl Settings {
    pub const fn quit_shortcut(&self) -> QuitShortcut {
        match (self.warn_before_quitting, self.press_twice_to_quit) {
            (false, _) => QuitShortcut::QuitAtOnce,
            (true, false) => QuitShortcut::ShowDialog,
            (true, true) => QuitShortcut::PressTwice,
        }
    }
}
