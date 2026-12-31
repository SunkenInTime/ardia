use std::ffi::OsStr;
use std::sync::Arc;

use gpui::{AnyWindowHandle, App, Window};
use state::{WindowId, windows::WindowKind};
use ui::UtilityWindowKind;

use crate::coordinator::AppCoordinator;
use crate::shell::{Shell, ShellBackend, ShellMode};

impl ShellBackend for Shell {
    const QUIT_WORDS: (&str, &str) = ("Quit", "quit");
    const SHOW_ONBOARDING_INTRO: bool = false;
    const NEW_WINDOWS_ASK_FOR_THE_FRONT: bool = false;
    const QUIT_QUESTIONS_ARE_APP_WIDE: bool = false;

    fn new_windows_take_the_keyboard() -> bool {
        let read = |name: &str| std::env::var_os(name);
        is_wayland_session(
            read("WAYLAND_DISPLAY").as_deref(),
            read("XDG_SESSION_TYPE").as_deref(),
        )
    }

    fn install_controls(cx: &mut App, _: ShellMode, _: &Arc<AppCoordinator>) {
        ui::alert::install_prompt_builder(cx);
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
        kind: ui::UtilityWindowKind,
        data_dir: Option<&std::path::Path>,
        cx: &App,
    ) -> Option<ui::UtilityPlacement> {
        crate::window_frames::saved_utility_placement(kind, data_dir, false, cx)
    }

    fn install_identity(_: &mut App) {}
    fn observe_utility(&self, _: UtilityWindowKind, _: AnyWindowHandle, _: &mut App) {}
    fn restore_minimized(_: &mut Window) {}
    fn activate_app(_: &mut App) {}
    fn dismiss_quit_question(&mut self, attempt: u64) {
        self.quit_question = std::rc::Weak::new();
        let ended = crate::close_warnings::quit_question_tag(attempt);
        crate::platform::close_warnings::withdraw(|_, tag| tag == Some(ended.as_str()));
    }
}

fn is_wayland_session(wayland_display: Option<&OsStr>, session_type: Option<&OsStr>) -> bool {
    wayland_display.is_some_and(|display| !display.is_empty())
        || session_type.is_some_and(|kind| kind == "wayland")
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
        let palette = move |appearance| ui::look::Look::new(&state, &shown_in, appearance).p;
        let coordinator = Arc::downgrade(&self.coordinator);
        crate::linux_update_kind::present_notice(cx, notice, carried, palette, move |url| {
            coordinator
                .upgrade()
                .ok_or_else(|| "Ardia is quitting".to_owned())?
                .open_in_tab_of(None, url)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wayland_session_is_one_even_when_ardia_runs_under_xwayland() {
        let session = |display: &str, kind: &str| {
            is_wayland_session(Some(OsStr::new(display)), Some(OsStr::new(kind)))
        };
        assert!(session("wayland-1", "wayland"));
        assert!(session("wayland-0", "tty"));
        assert!(session("", "wayland"));
        assert!(!session("", "x11"));
        assert!(!is_wayland_session(None, None));
    }
}
