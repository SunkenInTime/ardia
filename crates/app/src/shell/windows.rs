use std::sync::Weak;

use gpui::WindowHandle;

use crate::shell::{
    AnyWindowHandle, App, AppCoordinator, Arc, Shell, ShellBackend, ShellMode, UtilityWindowKind,
    WINDOWS_APP_ID, WINDOWS_APP_NAME, Window, WindowId, WindowKind,
};

impl ShellBackend for Shell {
    const QUIT_WORDS: (&str, &str) = ("Exit", "exit");
    const SHOW_ONBOARDING_INTRO: bool = false;
    const NEW_WINDOWS_ASK_FOR_THE_FRONT: bool = true;
    const QUIT_QUESTIONS_ARE_APP_WIDE: bool = false;

    fn new_windows_take_the_keyboard() -> bool {
        false
    }

    fn install_identity(cx: &mut App) {
        cx.set_app_identity(WINDOWS_APP_ID, WINDOWS_APP_NAME);
    }

    fn utility_placement(
        kind: UtilityWindowKind,
        data_dir: Option<&std::path::Path>,
        cx: &App,
    ) -> Option<ui::UtilityPlacement> {
        crate::window_frames::saved_utility_placement(kind, data_dir, true, cx)
    }

    fn install_controls(_: &mut App, _: ShellMode, app: &Arc<AppCoordinator>) {
        super::foreground::watch(app);
    }
    fn observe_browser(&self, _: &WindowId, _: WindowKind, handle: AnyWindowHandle, cx: &mut App) {
        let app = Arc::downgrade(&self.coordinator);
        if let Some(browser) = handle.downcast::<ui::BrowserWindowView>() {
            reconsider_pop_outs_with(browser, app, cx);
        } else if let Some(little) = handle.downcast::<ui::little_ardia::LittleArdiaWindowView>() {
            reconsider_pop_outs_with(little, app, cx);
        }
    }
    fn observe_utility(&self, _: UtilityWindowKind, _: AnyWindowHandle, _: &mut App) {}
    fn restore_minimized(_: &mut Window) {}
    fn activate_app(_: &mut App) {}
    fn dismiss_quit_question(_: u64) {}
}

fn reconsider_pop_outs_with<V: gpui::Render + 'static>(
    window: WindowHandle<V>,
    app: Weak<AppCoordinator>,
    cx: &mut App,
) {
    let _ = window.update(cx, |_, window, cx| {
        cx.observe_window_visibility(window, move |_, _, _, _| {
            if let Some(app) = app.upgrade() {
                app.ask_to_reconsider_pop_outs();
            }
        })
        .detach();
    });
}
