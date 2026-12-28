use std::collections::HashMap;
use std::sync::Weak;

use ardia_state::downloads::{WindowDownloads, downloads_running_in};
use gpui::WindowHandle;
use gpui_platform::{WindowsJumpListTask, WindowsTaskbarProgress};
use windows_sys::Win32::System::Recovery::{
    REGISTER_APPLICATION_RESTART_FLAGS, RESTART_NO_CRASH, RESTART_NO_HANG,
    RegisterApplicationRestart,
};

use crate::shell::{
    AnyWindowHandle, App, AppCoordinator, Arc, Shell, ShellBackend, ShellMode, UtilityWindowKind,
    WINDOWS_APP_ID, WINDOWS_APP_NAME, Window, WindowId, WindowKind,
};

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

    fn install_controls(_: &mut App, _: ShellMode, _: &Arc<AppCoordinator>) {}
    fn observe_browser(&self, _: &WindowId, _: WindowKind, handle: AnyWindowHandle, cx: &mut App) {
        let app = Arc::downgrade(&self.coordinator);
        if let Some(browser) = handle.downcast::<ardia_ui::BrowserWindowView>() {
            reconsider_pop_outs_with(browser, app, cx);
        } else if let Some(little) =
            handle.downcast::<ardia_ui::little_ardia::LittleArdiaWindowView>()
        {
            reconsider_pop_outs_with(little, app, cx);
        }
    }
    fn observe_utility(&self, _: UtilityWindowKind, _: AnyWindowHandle, _: &mut App) {}
    fn restore_minimized(_: &mut Window) {}
    fn activate_app(_: &mut App) {}
    fn dismiss_quit_question(_: u64) {}
}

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
    introduced: bool,
    shown: HashMap<WindowId, (isize, WindowsTaskbarProgress)>,
}

fn button(downloads: Option<WindowDownloads>) -> WindowsTaskbarProgress {
    match downloads {
        None => WindowsTaskbarProgress::Hidden,
        Some(WindowDownloads { part: None, .. }) => WindowsTaskbarProgress::Unmeasured,
        Some(WindowDownloads {
            part: Some(part),
            paused,
        }) => {
            let part = (part * 100.0).floor() / 100.0;
            if paused {
                WindowsTaskbarProgress::Paused(part)
            } else {
                WindowsTaskbarProgress::Running(part)
            }
        }
    }
}

fn offer_tasks() {
    let started =
        crate::counted::thread_under("ardia-jump-list", crate::counted::token(), move || {
            let tasks = TASKS.map(|(title, description, arguments)| WindowsJumpListTask {
                title: ardia_ui::i18n::tr(title).to_owned(),
                description: ardia_ui::i18n::tr(description).to_owned(),
                arguments: arguments.to_owned(),
                icon: std::env::current_exe().ok(),
            });
            if let Err(problem) = gpui_platform::windows_set_jump_list_tasks(WINDOWS_APP_ID, &tasks)
            {
                log::warn!("the taskbar menu has no Ardia tasks: {problem:#}");
            }
        });
    if let Err(problem) = started {
        log::warn!("the taskbar menu thread didn't start: {problem}");
    }
}

fn reopen_after_windows_restarts(arguments: &str) {
    const FLAGS: REGISTER_APPLICATION_RESTART_FLAGS = RESTART_NO_CRASH | RESTART_NO_HANG;
    let arguments: Vec<u16> = arguments.encode_utf16().chain([0]).collect();
    let answer = unsafe { RegisterApplicationRestart(arguments.as_ptr(), FLAGS) };
    if answer < 0 {
        log::warn!("Windows won't reopen Ardia after it restarts: {answer:#x}");
    }
}

fn started_private(config: &crate::CoordinatorConfig) -> bool {
    config.launch_window == Some(crate::launch_open::LaunchWindow::Private)
}

fn installed_instance(background: bool) -> bool {
    !background && !crate::system_probe::is_login_item_isolated()
}

impl Shell {
    pub(super) fn sync_taskbar(&mut self) {
        let taskbar = &mut self.menus.taskbar;
        if !std::mem::replace(&mut taskbar.introduced, true)
            && installed_instance(self.coordinator.config().background)
        {
            offer_tasks();
            let config = self.coordinator.config();
            if !started_private(config) {
                reopen_after_windows_restarts(&config.relaunch_flags.command_line());
            }
        }
        let state = self.coordinator.shown_state();
        let running = state
            .downloads
            .items()
            .iter()
            .any(|download| download.is_active());
        if !running && taskbar.shown.is_empty() {
            return;
        }
        taskbar
            .shown
            .retain(|window, _| state.window(window.as_str()).is_some());
        for window in state.windows.keys() {
            let Some(native) = self.coordinator.registered_app_window(window) else {
                continue;
            };
            let hwnd = native.as_ptr::<std::ffi::c_void>() as isize;
            let wanted = button(downloads_running_in(&state, window));
            let shown = taskbar
                .shown
                .get(window)
                .filter(|(on, _)| *on == hwnd)
                .map_or(WindowsTaskbarProgress::Hidden, |(_, progress)| *progress);
            if wanted == shown {
                continue;
            }
            if !gpui_platform::windows_set_taskbar_progress(hwnd, wanted) {
                continue;
            }
            if wanted == WindowsTaskbarProgress::Hidden {
                taskbar.shown.remove(window);
            } else {
                taskbar.shown.insert(window.clone(), (hwnd, wanted));
            }
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_taskbar_button_follows_the_windows_downloads() {
        let downloads = |part, paused| Some(WindowDownloads { part, paused });
        assert_eq!(button(None), WindowsTaskbarProgress::Hidden);
        assert_eq!(
            button(downloads(None, false)),
            WindowsTaskbarProgress::Unmeasured
        );
        assert_eq!(
            button(downloads(Some(0.429), false)),
            WindowsTaskbarProgress::Running(0.42)
        );
        assert_eq!(
            button(downloads(Some(0.5), true)),
            WindowsTaskbarProgress::Paused(0.5)
        );
    }

    #[test]
    fn every_task_is_a_switch_a_launch_understands() {
        use crate::launch_open::{LaunchWindow, launch_window_switch};
        assert_eq!(
            TASKS.map(|(_, _, switch)| launch_window_switch(&[switch])),
            [Some(LaunchWindow::New), Some(LaunchWindow::Private)]
        );
    }
}
