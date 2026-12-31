use state::settings::{OnLaunch, QuitShortcut};

use super::Options;

pub const WINDOWS_AND_TABS: Options = &[
    ("keep", "Keep windows and tabs"),
    ("unloaded", "Keep tabs unloaded"),
    ("close", "Start fresh"),
];

pub const fn on_launch_value(launch: OnLaunch) -> &'static str {
    match launch {
        OnLaunch::KeepWindowsAndTabs => "keep",
        OnLaunch::KeepTabsUnloaded => "unloaded",
        OnLaunch::StartFresh => "close",
    }
}

pub fn on_launch_from(value: &str) -> OnLaunch {
    match value {
        "unloaded" => OnLaunch::KeepTabsUnloaded,
        "close" => OnLaunch::StartFresh,
        _ => OnLaunch::KeepWindowsAndTabs,
    }
}

pub const QUIT_SHORTCUT: Options = &[
    ("off", "Don't ask"),
    ("dialog", "Show a dialog"),
    ("twice", "Press twice"),
];

pub const fn quit_shortcut_value(choice: QuitShortcut) -> &'static str {
    match choice {
        QuitShortcut::QuitAtOnce => "off",
        QuitShortcut::ShowDialog => "dialog",
        QuitShortcut::PressTwice => "twice",
    }
}
