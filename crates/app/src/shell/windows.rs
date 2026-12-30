use std::collections::HashMap;
use std::sync::Weak;

use gpui::WindowHandle;
use gpui_platform::WindowsTaskbarProgress;
use state::downloads::{WindowDownloads, downloads_running_in};

use crate::shell::{
    AnyWindowHandle, App, AppCoordinator, Arc, Shell, ShellBackend, ShellMode, UtilityWindowKind,
    WINDOWS_APP_ID, WINDOWS_APP_NAME, Window, WindowId, WindowKind,
};

#[derive(Default)]
pub(super) struct Taskbar {
    shown: HashMap<WindowId, (isize, WindowsTaskbarProgress)>,
}

fn button(downloads: Option<WindowDownloads>) -> WindowsTaskbarProgress {
    match downloads {
        None => WindowsTaskbarProgress::Hidden,
        Some(WindowDownloads {
            part: None,
            paused: true,
        }) => WindowsTaskbarProgress::Paused(1.0),
        Some(WindowDownloads { part: None, .. }) => WindowsTaskbarProgress::Unmeasured,
        Some(WindowDownloads {
            part: Some(part),
            paused,
        }) => {
            let part = (part * 100.0 + 1e-6).floor() / 100.0;
            if paused {
                WindowsTaskbarProgress::Paused(part)
            } else {
                WindowsTaskbarProgress::Running(part)
            }
        }
    }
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
        let taskbar = &mut self.menus.taskbar;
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
            button(downloads(None, true)),
            WindowsTaskbarProgress::Paused(1.0)
        );
        assert_eq!(
            button(downloads(Some(0.29), false)),
            WindowsTaskbarProgress::Running(0.29)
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
}
