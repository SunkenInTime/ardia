use crate::shell::{App, Shell, ShellBackend, WINDOWS_APP_ID, WINDOWS_APP_NAME};

impl ShellBackend for Shell {
    const QUIT_WORDS: (&str, &str) = ("Exit", "exit");

    fn install_identity(cx: &mut App) {
        cx.set_app_identity(WINDOWS_APP_ID, WINDOWS_APP_NAME);
    }

    fn utility_placement(
        kind: ardia_ui::UtilityWindowKind,
        data_dir: Option<&std::path::Path>,
        cx: &App,
    ) -> Option<ardia_ui::UtilityPlacement> {
        crate::window_frames::saved_utility_placement(kind, data_dir, true, cx)
    }
}
