use windows_sys::Win32::System::Recovery::{
    REGISTER_APPLICATION_RESTART_FLAGS, RESTART_NO_CRASH, RESTART_NO_HANG,
    RegisterApplicationRestart,
};

use crate::shell::{
    AnyWindowHandle, App, AppCoordinator, Arc, Shell, ShellBackend, ShellMode, UtilityWindowKind,
    WINDOWS_APP_ID, WINDOWS_APP_NAME, Window, WindowId, WindowKind,
};

fn reopen_after_windows_restarts(arguments: &str) {
    const FLAGS: REGISTER_APPLICATION_RESTART_FLAGS = RESTART_NO_CRASH | RESTART_NO_HANG;
    let arguments: Vec<u16> = arguments.encode_utf16().chain([0]).collect();
    let answer = unsafe { RegisterApplicationRestart(arguments.as_ptr(), FLAGS) };
    if answer < 0 {
        log::warn!("Windows won't reopen Ardia after it restarts: {answer:#x}");
    }
}

fn installed_instance(config: &crate::CoordinatorConfig) -> bool {
    !config.background && !config.scratch && !crate::system_probe::is_login_item_isolated()
}

fn started_private(config: &crate::CoordinatorConfig) -> bool {
    config.launch_window == Some(crate::launch_open::LaunchWindow::Private)
}

impl ShellBackend for Shell {
    const QUIT_WORDS: (&str, &str) = ("Exit", "exit");
    const SHOW_ONBOARDING_INTRO: bool = false;
    const NEW_WINDOWS_ASK_FOR_THE_FRONT: bool = true;
    const QUIT_QUESTIONS_ARE_APP_WIDE: bool = false;

    fn install_identity(cx: &mut App) {
        cx.set_app_identity(WINDOWS_APP_ID, WINDOWS_APP_NAME);
    }

    fn utility_placement(
        kind: UtilityWindowKind,
        data_dir: Option<&std::path::Path>,
        cx: &App,
    ) -> Option<ardia_ui::UtilityPlacement> {
        crate::window_frames::saved_utility_placement(kind, data_dir, true, cx)
    }

    fn install_controls(_: &mut App, _: ShellMode, coordinator: &Arc<AppCoordinator>) {
        let config = coordinator.config();
        if installed_instance(config) && !started_private(config) {
            reopen_after_windows_restarts(&config.relaunch_flags.command_line());
        }
    }
    fn observe_browser(&self, _: &WindowId, _: WindowKind, _: AnyWindowHandle, _: &mut App) {}
    fn observe_utility(&self, _: UtilityWindowKind, _: AnyWindowHandle, _: &mut App) {}
    fn restore_minimized(_: &mut Window) {}
    fn activate_app(_: &mut App) {}
    fn dismiss_quit_question(_: u64) {}
}
