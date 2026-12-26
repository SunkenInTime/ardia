use super::{AnyWindowHandle, App, AppCoordinator, Shell, ShellBackend, WindowId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadsQuestion {
    pub title: String,
    pub detail: String,
    pub leave: String,
    pub keep: String,
}

impl DownloadsQuestion {
    pub fn new(count: u32, quitting: bool) -> Self {
        if quitting {
            return Self::quitting(count);
        }
        let detail = if count == 1 {
            "A download is still in progress. Closing the window cancels it.".to_owned()
        } else {
            format!("{count} downloads are still in progress. Closing the window cancels them.")
        };
        Self {
            title: "Close and cancel downloads?".to_owned(),
            detail,
            leave: "Close".to_owned(),
            keep: "Keep Downloading".to_owned(),
        }
    }

    fn quitting(count: u32) -> Self {
        let (leave, verb) = Shell::QUIT_WORDS;
        let detail = if count == 1 {
            format!(
                "You have 1 download in progress. If you {verb} now, this download will be canceled."
            )
        } else {
            format!(
                "You have {count} downloads in progress. If you {verb} now, these downloads will be canceled."
            )
        };
        Self {
            title: format!("Are you sure you want to {verb} Ardia?"),
            detail,
            leave: leave.to_owned(),
            keep: "Cancel".to_owned(),
        }
    }

    pub fn prompt(
        &self,
        window: &mut gpui::Window,
        cx: &mut App,
    ) -> futures::channel::oneshot::Receiver<usize> {
        ardia_ui::host::confirmation_prompt(false, &self.detail, &self.leave, &self.keep).show(
            window,
            cx,
            &self.title,
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DownloadsChoice {
    pub(super) leave: bool,
    pub(super) chosen: bool,
}

impl DownloadsChoice {
    pub(super) fn chosen(leave: bool) -> Self {
        Self {
            leave,
            chosen: true,
        }
    }

    pub(super) fn unchosen(leave: bool) -> Self {
        Self {
            leave,
            chosen: false,
        }
    }
}

impl Shell {
    pub(super) fn window_to_ask(
        app: &AppCoordinator,
        named: Option<&WindowId>,
        cx: &App,
    ) -> Option<AnyWindowHandle> {
        if let Some(window) = named {
            return app.gpui_window(window).or_else(|| cx.active_window());
        }
        let id = ardia_ui::keybindings::page_keyboard::window_with_keyboard(cx)?;
        cx.windows()
            .into_iter()
            .find(|window| window.window_id() == id)
    }

    pub(super) fn ask_about_downloads(
        &mut self,
        window: Option<WindowId>,
        question: DownloadsQuestion,
        unanswerable: bool,
        cx: &mut App,
        answer: impl FnOnce(DownloadsChoice) + 'static,
    ) {
        let shown = Self::window_to_ask(&self.coordinator, window.as_ref(), cx);
        let prompt = shown.and_then(|handle| {
            handle
                .update(cx, |_, window, cx| question.prompt(window, cx))
                .ok()
        });
        let carried = crate::counted::carried();
        match prompt {
            Some(prompt) => cx
                .spawn(async move |_| {
                    let choice = match prompt.await {
                        Ok(choice) => DownloadsChoice::chosen(choice == 0),
                        Err(_) => DownloadsChoice::unchosen(false),
                    };
                    let _counting = carried.enter();
                    answer(choice)
                })
                .detach(),
            None => Self::ask_without_a_window(&self.coordinator, question, unanswerable, answer),
        }
    }
}
