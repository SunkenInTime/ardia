use crate::shell::{
    AnyWindowHandle, App, AppCoordinator, Arc, DownloadsQuestion, Shell, ShellBackend, ShellMode,
    UtilityWindowKind, WINDOWS_APP_ID, WINDOWS_APP_NAME, Window, WindowId, WindowKind,
};

impl ShellBackend for Shell {
    const QUIT_WORDS: (&str, &str) = ("Exit", "exit");
    const SHOW_ONBOARDING_INTRO: bool = false;

    fn install_identity(cx: &mut App) {
        cx.set_app_identity(WINDOWS_APP_ID, WINDOWS_APP_NAME);
    }

    fn show_downloads(
        question: &DownloadsQuestion,
        window: &mut Window,
        cx: &mut App,
    ) -> futures::channel::oneshot::Receiver<usize> {
        question.prompt(window, cx)
    }

    fn utility_placement(_: UtilityWindowKind) -> Option<ardia_ui::UtilityPlacement> {
        None
    }

    fn install_controls(_: &mut App, _: ShellMode, _: &Arc<AppCoordinator>) {}
    fn observe_browser(&self, _: &WindowId, _: WindowKind, _: AnyWindowHandle, _: &mut App) {}
    fn observe_utility(&self, _: UtilityWindowKind, _: AnyWindowHandle, _: &mut App) {}
    fn restore_minimized(_: &mut Window) {}
    fn activate_app(_: &mut App) {}
    fn dismiss_quit_question(_: u64) {}
}
