use super::{
    AnyWindowHandle, App, AppCoordinator, Arc, ShellMode, UtilityWindowKind, Window, WindowId,
    WindowKind,
};

pub(crate) trait ShellBackend {
    const QUIT_WORDS: (&'static str, &'static str);
    const SHOW_ONBOARDING_INTRO: bool;
    const NEW_WINDOWS_ASK_FOR_THE_FRONT: bool;
    const QUIT_QUESTIONS_ARE_APP_WIDE: bool;

    fn new_windows_take_the_keyboard() -> bool;
    fn install_identity(cx: &mut App);
    fn install_controls(cx: &mut App, mode: ShellMode, coordinator: &Arc<AppCoordinator>);
    fn observe_browser(
        &self,
        window: &WindowId,
        kind: WindowKind,
        handle: AnyWindowHandle,
        cx: &mut App,
    );
    fn observe_utility(&self, kind: UtilityWindowKind, handle: AnyWindowHandle, cx: &mut App);
    fn restore_minimized(window: &mut Window);
    fn activate_app(cx: &mut App);
    fn dismiss_quit_question(&mut self, attempt: u64);
    fn utility_placement(
        kind: UtilityWindowKind,
        data_dir: Option<&std::path::Path>,
        cx: &App,
    ) -> Option<ui::UtilityPlacement>;
}
