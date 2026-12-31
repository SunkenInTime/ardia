use futures::future::{Either, select};

use super::{AnyWindowHandle, App, AppCoordinator, Shell, ShellBackend, WindowId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadsQuestion {
    pub title: String,
    pub detail: String,
    pub leave: String,
    pub keep: String,
    pub quitting: bool,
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
            quitting,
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
            quitting: true,
        }
    }

    pub fn prompt(
        &self,
        window: &mut gpui::Window,
        cx: &mut App,
    ) -> futures::channel::oneshot::Receiver<usize> {
        ui::host::confirmation_prompt(false, &self.detail, &self.leave, &self.keep).show(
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
        let Some(id) = ui::keybindings::page_keyboard::window_with_keyboard(cx) else {
            let last = app.focused_window().filter(|_| !app.config().background)?;
            return app.gpui_window(&last);
        };
        cx.windows()
            .into_iter()
            .find(|window| window.window_id() == id)
    }

    pub(super) fn quit_asks_in(
        &mut self,
        window: Option<AnyWindowHandle>,
    ) -> Option<std::rc::Rc<AnyWindowHandle>> {
        let asking = window.map(std::rc::Rc::new);
        self.quit_question = asking
            .as_ref()
            .map_or_else(Default::default, std::rc::Rc::downgrade);
        asking
    }

    pub(super) fn come_forward_to_ask(&self, named: Option<&WindowId>, cx: &mut App) {
        let app = &self.coordinator;
        if app.config().background {
            return;
        }
        let asking = self.quit_question.upgrade().map(|asking| *asking);
        let window = asking
            .or_else(|| named.and_then(|window| app.gpui_window(window)))
            .or_else(|| {
                (!Self::QUIT_QUESTIONS_ARE_APP_WIDE)
                    .then(|| Self::window_to_ask(app, None, cx))
                    .flatten()
            });
        let Some(window) = window else {
            return Self::activate_app(cx);
        };
        let front = ui::keybindings::page_keyboard::window_with_keyboard(cx);
        if Self::QUIT_QUESTIONS_ARE_APP_WIDE || front != Some(window.window_id()) {
            Self::focus_window(window, None, cx);
        }
    }

    pub(super) fn ask_about_downloads(
        &mut self,
        window: Option<WindowId>,
        question: DownloadsQuestion,
        unanswerable: bool,
        cx: &mut App,
        answer: impl FnOnce(DownloadsChoice) + 'static,
    ) {
        let kept = futures::future::pending();
        self.ask_about_downloads_until(kept, window, question, unanswerable, cx, answer);
    }

    pub(super) fn ask_about_downloads_until(
        &mut self,
        withdrawn: impl Future<Output = ()> + Unpin + 'static,
        window: Option<WindowId>,
        question: DownloadsQuestion,
        unanswerable: bool,
        cx: &mut App,
        answer: impl FnOnce(DownloadsChoice) + 'static,
    ) {
        let shown = Self::window_to_ask(&self.coordinator, window.as_ref(), cx);
        let prompt = shown.and_then(|handle| {
            handle
                .update(cx, |_, window, cx| {
                    let answer = question.prompt(window, cx);
                    (handle, answer, window.active_prompt_id())
                })
                .ok()
        });
        let carried = crate::counted::carried();
        match prompt {
            Some((handle, prompt, drawn)) => {
                let asking = question.quitting.then(|| self.quit_asks_in(shown));
                cx.spawn(async move |cx| {
                    let settled = select(withdrawn, prompt).await;
                    let _counting = carried.enter();
                    let choice = match settled {
                        Either::Left(_) => {
                            if let Some(drawn) = drawn {
                                let _ = handle
                                    .update(cx, |_, window, cx| window.dismiss_prompt(drawn, cx));
                            }
                            telemetry::counts::count("quit_questions_dismissed");
                            log::info!("the downloads question closed because its quit ended");
                            return;
                        }
                        Either::Right((Ok(choice), _)) => DownloadsChoice::chosen(choice == 0),
                        Either::Right((Err(_), _)) => DownloadsChoice::unchosen(false),
                    };
                    drop(asking);
                    answer(choice)
                })
                .detach()
            }
            None => Self::ask_without_a_window(&self.coordinator, question, unanswerable, answer),
        }
    }
}
