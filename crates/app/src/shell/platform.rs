use super::{
    App, AppCoordinator, DownloadsChoice, DownloadsQuestion, Shell, ShellEffect, WakeReceiver,
};

use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use zeroize::Zeroizing;

use crate::platform::shell_backend as native;
#[cfg(windows)]
#[path = "foreground.rs"]
mod foreground;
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
    CopyConcealed(ConcealedCopy),
}

#[derive(Clone)]
pub struct ConcealedCopy {
    text: Arc<Zeroizing<String>>,
    copied: crate::counted::Counted<SyncSender<bool>>,
}

impl PartialEq for ConcealedCopy {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.text, &other.text)
    }
}

impl std::fmt::Debug for ConcealedCopy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ConcealedCopy")
    }
}

impl PlatformEffect {
    pub fn copy_concealed(text: &str) -> (Self, Receiver<bool>) {
        let (copied, answer) = sync_channel(1);
        let copied = crate::counted::Counted::new(copied);
        let text = Arc::new(Zeroizing::new(text.to_owned()));
        (Self::CopyConcealed(ConcealedCopy { text, copied }), answer)
    }

    pub(crate) fn apply(self, shell: &mut Shell, cx: &mut App) {
        match self {
            Self::ChooseSyncFolder { id, prompt } => shell.choose_sync_folder(id, prompt, cx),
            Self::ApplyAppIcon => shell.apply_app_icon(cx),
            Self::UpdateNotice(notice, carried) => shell.show_update_notice(notice, carried, cx),
            Self::CopyConcealed(ConcealedCopy { text, copied }) => {
                if !shell.coordinator.hidden_instance() {
                    let answer = move |succeeded| {
                        let _ = copied.get().try_send(succeeded);
                    };
                    cx.write_concealed_to_clipboard(text.to_string(), Box::new(answer));
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct MenuState {}

impl MenuState {
    pub(super) fn invalidate(&mut self) {}
}

pub(super) fn install_shift_layer(_: &mut App) {}

impl Shell {
    pub(super) fn sync_menu(&mut self, _: &mut App) {}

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
                    let folder = ui::file_prompt::chosen_path(paths, "sync folder")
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
        crate::global_hotkey::note_app_active(coordinator, in_front);
        #[cfg(windows)]
        let Some(active) = foreground::ardia_in_front(active) else {
            return;
        };
        let before = coordinator.bridge.lock().app_active.replace(active);
        if before.is_some_and(|before| before != active) {
            crate::control_events::emit(
                crate::control_signals::activity_event(active),
                serde_json::json!({}),
            );
        }
    }
}

#[cfg(test)]
#[path = "platform_tests.rs"]
mod tests;
