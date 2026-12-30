use std::sync::Weak;

use gpui::WindowHandle;
use gpui_platform::WindowsJumpListTask;

use crate::shell::{
    AnyWindowHandle, App, AppCoordinator, Arc, Shell, ShellBackend, ShellMode, UtilityWindowKind,
    WINDOWS_APP_ID, WINDOWS_APP_NAME, Window, WindowId, WindowKind,
};

const TASKS: [(&str, &str, &str); 2] = [
    ("New Window", "Open a new window", "--new-window"),
    (
        "New Incognito Window",
        "Open a window that keeps no history",
        "--incognito",
    ),
];

#[derive(Default)]
pub(super) struct Taskbar {
    offered: Option<ui::i18n::Locale>,
}

fn tasks() -> [WindowsJumpListTask; 2] {
    TASKS.map(|(title, description, arguments)| WindowsJumpListTask {
        title: ui::i18n::tr(title).to_owned(),
        description: ui::i18n::tr(description).to_owned(),
        arguments: arguments.to_owned(),
        icon: std::env::current_exe().ok(),
    })
}

fn offer(tasks: [WindowsJumpListTask; 2]) {
    let started =
        crate::counted::thread_under("ardia-jump-list", crate::counted::token(), move || {
            if let Err(problem) = gpui_platform::windows_set_jump_list_tasks(WINDOWS_APP_ID, &tasks)
            {
                log::warn!("the taskbar menu has no Ardia tasks: {problem:#}");
            }
        });
    if let Err(problem) = started {
        log::warn!("the taskbar menu thread didn't start: {problem}");
    }
}

fn installed_instance(config: &crate::CoordinatorConfig) -> bool {
    !config.background && !config.scratch && !crate::system_probe::is_login_item_isolated()
}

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

    fn install_controls(_: &mut App, _: ShellMode, _: &Arc<AppCoordinator>) {}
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

impl Shell {
    pub(super) fn sync_taskbar(&mut self) {
        let locale = ui::i18n::active();
        if self.menus.taskbar.offered.replace(locale) != Some(locale)
            && installed_instance(self.coordinator.config())
        {
            offer(tasks());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_task_is_a_switch_a_launch_understands() {
        use crate::launch_open::{LaunchWindow, launch_window_switch};
        assert_eq!(
            TASKS.map(|(_, _, switch)| launch_window_switch(&[switch])),
            [Some(LaunchWindow::New), Some(LaunchWindow::Private)]
        );
    }

    #[test]
    fn every_task_is_worded_in_the_language_ardia_uses() {
        let chinese = ui::i18n::with_locale(ui::i18n::Locale::SimplifiedChinese, tasks);
        for ((title, description, _), task) in TASKS.into_iter().zip(chinese) {
            assert_ne!(task.title, title);
            assert_ne!(task.description, description);
        }
    }
}
