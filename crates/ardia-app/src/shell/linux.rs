use std::sync::Arc;

use ardia_state::{WindowId, windows::WindowKind};
use ardia_ui::UtilityWindowKind;
use gpui::{AnyWindowHandle, App, Window};

use crate::coordinator::AppCoordinator;
use crate::shell::{DownloadsQuestion, Shell, ShellBackend, ShellMode};

impl ShellBackend for Shell {
    const QUIT_WORDS: (&str, &str) = ("Quit", "quit");
    const SHOW_ONBOARDING_INTRO: bool = false;

    fn install_controls(cx: &mut App, _: ShellMode, _: &Arc<AppCoordinator>) {
        ardia_ui::alert::install_prompt_builder(cx);
    }

    fn observe_browser(
        &self,
        window: &WindowId,
        _: WindowKind,
        handle: AnyWindowHandle,
        cx: &mut App,
    ) {
        crate::host_window::backend::observe(&self.coordinator, window, handle, cx);
    }

    fn utility_placement(
        kind: UtilityWindowKind,
        data_dir: Option<&std::path::Path>,
        cx: &App,
    ) -> Option<ardia_ui::UtilityPlacement> {
        crate::window_frames::saved_utility_placement(kind, data_dir, false, cx)
    }

    fn show_downloads(
        question: &DownloadsQuestion,
        window: &mut Window,
        cx: &mut App,
    ) -> futures::channel::oneshot::Receiver<usize> {
        ardia_ui::host::confirmation_prompt(
            false,
            &question.detail,
            &question.leave,
            &question.keep,
        )
        .show(window, cx, &question.title)
    }

    fn install_identity(_: &mut App) {}
    fn observe_utility(&self, _: UtilityWindowKind, _: AnyWindowHandle, _: &mut App) {}
    fn restore_minimized(_: &mut Window) {}
    fn activate_app(_: &mut App) {}
    fn dismiss_quit_question(_: u64) {}
}

pub use crate::linux_update_kind::UpdateNotice;

impl Shell {
    pub(crate) fn show_update_notice(
        &mut self,
        notice: UpdateNotice,
        carried: crate::counted::Carried,
        cx: &mut App,
    ) {
        let state = self.coordinator.store().snapshot();
        let shown_in = self
            .coordinator
            .focused_window()
            .map(|window| window.as_str().to_owned())
            .unwrap_or_default();
        let palette = move |appearance| ardia_ui::look::Look::new(&state, &shown_in, appearance).p;
        let coordinator = Arc::downgrade(&self.coordinator);
        crate::linux_update_kind::present_notice(cx, notice, carried, palette, move |url| {
            coordinator
                .upgrade()
                .ok_or_else(|| "Ardia is quitting".to_owned())?
                .open_in_tab_of(None, url)
        });
    }
}
