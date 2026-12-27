use ardia_state::commands::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandHome {
    Window,
    App,
    Platform,
}

pub const APP_MENU_COMMANDS: &[&str] = &[
    "about",
    "checkForUpdates",
    "toggleKeepOnTop",
    "undo",
    "redo",
    "quit",
    "closeWindow",
];

pub fn home(command: Command) -> CommandHome {
    home_on(
        ardia_state::platform::PlatformProfile::current().platform,
        command,
    )
}

pub fn home_on(platform: ardia_state::platform::Platform, command: Command) -> CommandHome {
    use Command::*;
    match command {
        Quit
        | ReopenClosedWindow
        | RestoreClosed
        | CopyDiagnostics
        | CopyLastFreeze
        | VideoTour
        | ReleaseNotes
        | TaskManager
        | CaretBrowsing
        | EmailPageLocation
        | MinimizeAll
        | ArrangeInFront
        | CaptureVisiblePage
        | CaptureFullPage
        | SearchWithLittleArdia => CommandHome::App,
        Undo | Redo
            if ardia_state::platform::PlatformProfile::for_os(platform)
                .capabilities
                .app_handles_undo_redo() =>
        {
            CommandHome::App
        }
        Undo | Redo | Cut | Copy | Paste | PasteAndMatchStyle | SelectAll => CommandHome::Platform,
        NewTab
        | NewWindow
        | NewIncognitoWindow
        | NewLittleArdia
        | ToggleOpenLinksInLittleArdia
        | ReopenClosedTab
        | ClearRecentlyClosed
        | FocusCommandBar
        | CloseTab
        | CloseAllTabs
        | CloseDuplicateTabs
        | Print
        | CopyUrl
        | CopyUrlAsMarkdown
        | FindInPage
        | FindNext
        | FindPrevious
        | HideElement
        | ShowHiddenElements
        | Capture
        | SetAppearance
        | Reload
        | ForceReload
        | ToggleTabLayout
        | SetTabLayout
        | ToggleSidebarSide
        | ToggleSidebar
        | ToggleSidePanel
        | ToggleCompactToolbar
        | TogglePinnedFold
        | OpenSplitPane
        | OpenSplitPaneBelow
        | UseSelectionForFind
        | FindAndReplace
        | JumpToSelection
        | FocusNextPane
        | FocusPreviousPane
        | MoveSplitPaneLeft
        | MoveSplitPaneRight
        | MoveSplitPaneUp
        | MoveSplitPaneDown
        | ToggleFullUrl
        | ToggleJavaScriptFromAppleEvents
        | ToggleAddressBar
        | ToggleMinimalism
        | Cast
        | ZoomReset
        | ZoomIn
        | ZoomOut
        | DevTools
        | ToggleDevTools
        | JavaScriptConsole
        | InspectElements
        | ViewSource
        | Back
        | Forward
        | NextTab
        | PreviousTab
        | SelectTab
        | SelectLastTab
        | TogglePin
        | TogglePinnedRow
        | DuplicateTab
        | MoveTabToProfile
        | MoveTabToWindow
        | BookmarkPage
        | AddBookmarkToFolder
        | OpenBookmark
        | AddFolderToSidebar
        | RestoreArcFolders
        | ToggleMute
        | TogglePageEngine
        | ToggleReader
        | ToggleAdaptiveDarkMode
        | ToggleAdaptiveDarkModeForSite
        | Downloads
        | MergeAllWindows
        | SwitchProfile
        | NextProfile
        | PreviousProfile
        | NewProfile
        | OpenSettings
        | ImportBrowserData
        | ShowHistory
        | ClearBrowsingData
        | ManageBookmarks
        | ExportBookmarks
        | BookmarkAllTabs
        | SetBookmarksBar
        | ToggleBookmarksBar
        | NewTabInGroup
        | NewGroupWithTabs
        | CleanUpTabs
        | TidyPins
        | SortTabs
        | SearchTabs
        | RenameTab
        | ChangeTabIcon
        | ReturnToPinnedUrl
        | TabSwitcher
        | Share
        | ReportProblem
        | KeyboardShortcuts
        | ShowOnboarding
        | ToolTour
        | OpenExtension
        | AddExtension
        | ManageExtensions
        | PinExtensions
        | ManagePlugins
        | PluginInspector
        | Autofill
        | OpenFile
        | SavePage
        | InstallPageAsApp
        | OpenInApp
        | PrintWithSystemDialog
        | Stop
        | MoveTabDown
        | MoveTabUp
        | CloseTabGroup
        | OpenProfileMenu
        | OpenPeekAsTab
        | ClosePeek
        | UndoClearTabs
        | Hide
        | HideOthers
        | ShowAll
        | CloseWindow
        | ToggleFullScreen
        | Minimize
        | Zoom => CommandHome::Window,
    }
}

pub fn opens_its_own_window(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        NewWindow
            | NewIncognitoWindow
            | NewLittleArdia
            | SearchWithLittleArdia
            | ReopenClosedWindow
            | ImportBrowserData
            | ShowOnboarding
            | PluginInspector
    )
}

pub fn acts_on_the_front_window(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        Undo | Redo
            | Cut
            | Copy
            | Paste
            | PasteAndMatchStyle
            | SelectAll
            | CloseWindow
            | ToggleFullScreen
            | Minimize
            | Zoom
            | Hide
            | HideOthers
            | ShowAll
            | FocusNextPane
            | FocusPreviousPane
    )
}

pub fn id_opens_its_own_window(id: &str) -> bool {
    Command::parse_id(id).is_some_and(|(command, _)| opens_its_own_window(command))
}

pub fn home_of(id: &str) -> Option<CommandHome> {
    Command::parse_id(id).map(|(command, _)| home(command))
}

pub fn home_of_on(platform: ardia_state::platform::Platform, id: &str) -> Option<CommandHome> {
    Command::parse_id(id).map(|(command, _)| home_on(platform, command))
}

pub fn runs_without_a_window(command: Command) -> bool {
    use Command::*;
    let spec = command.spec();
    if spec.toggles.is_some() || spec.chooses.is_some() {
        return true;
    }
    matches!(
        command,
        NewWindow
            | NewIncognitoWindow
            | NewLittleArdia
            | SearchWithLittleArdia
            | ToggleOpenLinksInLittleArdia
            | ReopenClosedTab
            | ReopenClosedWindow
            | RestoreClosed
            | ToggleSidebarSide
            | OpenSettings
            | OpenFile
            | ImportBrowserData
            | ShowOnboarding
            | PluginInspector
            | CopyDiagnostics
            | CopyLastFreeze
            | VideoTour
            | ReleaseNotes
            | ReportProblem
            | MinimizeAll
            | ArrangeInFront
            | Quit
    )
}

pub fn id_runs_without_a_window(id: &str) -> bool {
    Command::parse_id(id).is_some_and(|(command, choice)| {
        runs_without_a_window(command) && (choice.is_some() || command.spec().chooses.is_none())
    })
}
