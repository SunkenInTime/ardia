use super::{
    App, AppCoordinator, DownloadsChoice, DownloadsQuestion, Shell, ShellEffect, WakeReceiver,
};

use crate::platform::shell_backend as native;
#[cfg(windows)]
#[path = "windows.rs"]
mod windows;

#[derive(Clone, Debug, PartialEq)]
pub enum PlatformEffect {
    ChooseSyncFolder {
        id: uuid::Uuid,
        prompt: &'static str,
    },
    ApplyAppIcon,
    UpdateNotice(native::UpdateNotice, crate::counted::Carried),
}

impl PlatformEffect {
    pub(super) fn apply(self, shell: &mut Shell, cx: &mut App) {
        match self {
            Self::ChooseSyncFolder { id, prompt } => shell.choose_sync_folder(id, prompt, cx),
            Self::ApplyAppIcon => shell.apply_app_icon(cx),
            Self::UpdateNotice(notice, carried) => shell.show_update_notice(notice, carried, cx),
        }
    }
}

#[derive(Default)]
pub(super) struct MenuState {
    #[cfg(windows)]
    taskbar: windows::Taskbar,
}

impl MenuState {
    pub(super) fn invalidate(&mut self) {}
}

pub(super) fn install_shift_layer(_: &mut App) {}

impl Shell {
    pub(super) fn sync_menu(&mut self, _: &mut App) {
        #[cfg(windows)]
        self.sync_taskbar();
    }

    pub(super) async fn wait_for_pump(
        &mut self,
        wakes: &mut WakeReceiver,
        _: impl FnMut(&mut Self),
    ) -> bool {
        wakes.recv().await.is_some()
    }

    fn choose_sync_folder(&self, id: uuid::Uuid, prompt: &'static str, cx: &mut App) {
        if self.coordinator.pending_sync_picker(id) {
            let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some(prompt.into()),
            });
            let coordinator = self.coordinator.clone();
            self.coordinator
                .spawn_under(crate::counted::token(), async move {
                    let folder = ardia_ui::file_prompt::chosen_path(paths, "sync folder")
                        .await
                        .and_then(|path| path.into_os_string().into_string().ok());
                    coordinator.answer_sync_picker(id, folder);
                });
        }
    }

    fn apply_app_icon(&self, cx: &mut App) {
        let coordinator = self.coordinator.weak();
        crate::app_icon_choice::apply_to_windows(cx, move || {
            if let Some(coordinator) = coordinator.upgrade() {
                coordinator.effect(ShellEffect::Platform(PlatformEffect::ApplyAppIcon));
            }
        });
    }

    pub(super) fn ask_about_quitting_with_downloads(
        &mut self,
        count: u32,
        attempt: u64,
        cx: &mut App,
    ) {
        let coordinator = self.coordinator.clone();
        let no_window_is_open = coordinator.focused_window().is_none();
        self.ask_about_downloads(
            None,
            DownloadsQuestion::new(count, true),
            no_window_is_open,
            cx,
            move |choice: DownloadsChoice| {
                if choice.leave {
                    coordinator.quit_with_downloads_confirmed(attempt);
                } else {
                    coordinator.quit_with_downloads_declined(attempt);
                }
            },
        );
    }

    pub(super) fn ask_without_a_window(
        _: &AppCoordinator,
        _: DownloadsQuestion,
        unanswerable: bool,
        answer: impl FnOnce(DownloadsChoice) + 'static,
    ) {
        log::warn!("there's no window to ask about the downloads in");
        answer(DownloadsChoice::unchosen(unanswerable));
    }

    pub(super) fn answer_dock_click(app: &AppCoordinator, cx: &mut App) {
        app.answer_dock_click(cx, |_| true, || false);
    }

    pub(super) fn note_app_active(coordinator: &AppCoordinator, active: bool, in_front: bool) {
        crate::calendar::note_app_active(coordinator, active);
        crate::control_signals::note_app_active(active);
        coordinator.post(AppCoordinator::reconsider_pop_outs);
        crate::global_hotkey::note_app_active(coordinator, in_front);
    }
}
