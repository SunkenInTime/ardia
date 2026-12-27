use ardia_state::windows::WindowKind;
use ardia_state::{TabId, WindowId};
use ardia_ui::UtilityWindowKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostedWindow {
    pub window: usize,
    pub view: usize,
}

#[derive(Debug, PartialEq)]
pub enum ShellEffect {
    OpenBrowserWindow {
        window: WindowId,
        kind: WindowKind,
        host: Option<HostedWindow>,
    },
    CloseWindow {
        window: WindowId,
    },
    FocusWindow {
        window: WindowId,
    },
    FocusWindowBehindWebApp {
        window: WindowId,
    },
    FocusWindowWithToken {
        window: WindowId,
        token: String,
    },
    ShowQuestion {
        window: WindowId,
    },
    DockReopened,
    ActivateNotification {
        window: WindowId,
        token: Option<String>,
    },
    OpenUtility(UtilityWindowKind),
    OpenOnboardingPicker,
    IntroClosed {
        was_active: bool,
    },
    UtilityCommand {
        kind: UtilityWindowKind,
        command: String,
    },
    OpenSettings {
        destination: Option<ardia_ui::settings::SettingsDestination>,
        activate: bool,
    },
    Platform(crate::shell::PlatformEffect),
    OpenPluginSettings(String),
    ConfirmCloseWithDownloads {
        window: Option<WindowId>,
        request: u64,
        count: u32,
        quitting: bool,
    },
    ConfirmQuitWithDownloads {
        count: u32,
        attempt: u64,
    },
    DismissQuitQuestion {
        attempt: u64,
    },
    ComeForwardToAsk {
        window: Option<WindowId>,
    },
    PluginPageMenu(TabId),
    WebPageMenu {
        window: WindowId,
        tab: TabId,
        menu: u64,
        slot: ardia_engine::Rect,
        at: (f64, f64),
    },
    InstallMenu,
    Copy(String),
    CopyDiagnostics(String),
    CopyImage(crate::capture::ImageCopy),
    Quit,
    WindowsRanOut,
    SyntheticInput {
        window: WindowId,
        steps: Vec<crate::synthetic_input::Step>,
    },
    RunCommand {
        window: WindowId,
        window_number: Option<isize>,
        command: String,
        mouse_flags: Option<u64>,
    },
    DismissOverlay {
        window: WindowId,
        generation: u64,
    },
    InterruptHoverCards {
        window: WindowId,
    },
    RunPageShortcut {
        window: WindowId,
        command: String,
        hold: u64,
        pressed: Vec<String>,
        is_repeat: bool,
        key_hold: gpui::KeyHold,
    },
    AskControlPeer {
        question: crate::control_doorbell::Question,
        window: Option<WindowId>,
    },
    DismissControlPeer {
        ask: u64,
    },
    Confirm(crate::webkit::tabs::ConfirmRequest),
    ChoosePath {
        id: u64,
        request: crate::path_picker::PathRequest,
    },
    ChooseFilesToOpen {
        window: Option<WindowId>,
        private: bool,
    },
    DisplayOptions(ardia_ui::look::DisplayOptions),
    SystemReduceMotion(bool),
    ScreenLocked,
    ToggleKeepOnTop {
        window: WindowId,
    },
    ShowAbout,
    MinimizeAll,
    ArrangeInFront,
    ToggleLittleSearch {
        activation: Option<String>,
    },
    TrimMemory,
}

impl ShellEffect {
    pub(crate) fn open_settings(
        destination: Option<ardia_ui::settings::SettingsDestination>,
    ) -> Self {
        Self::OpenSettings {
            destination,
            activate: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    Activate,
    ShowInactive,
}
