use ardia_state::WindowId;
use futures::channel::oneshot;

use super::ConfirmRequest;
use crate::coordinator::{AppCoordinator, ShellEffect};

impl AppCoordinator {
    pub(crate) fn ask_confirmation(
        &self,
        window: Option<WindowId>,
        question: ardia_ui::host::Confirmation,
        cancel: &str,
    ) -> oneshot::Receiver<bool> {
        self.ask_confirmation_with(window, question, cancel, false)
    }

    pub(crate) fn ask_confirmation_with(
        &self,
        window: Option<WindowId>,
        question: ardia_ui::host::Confirmation,
        cancel: &str,
        keeps_open_dialog: bool,
    ) -> oneshot::Receiver<bool> {
        let (answer, reply) = oneshot::channel();
        let id = {
            let mut bridge = self.bridge.lock();
            bridge.webkit.next_confirm += 1;
            let id = bridge.webkit.next_confirm;
            bridge.webkit.confirms.insert(id, answer);
            id
        };
        self.effect(ShellEffect::Confirm(ConfirmRequest {
            id,
            window,
            title: question.title,
            message: question.message,
            confirm: question.confirm,
            cancel: cancel.to_owned(),
            destructive: question.destructive,
            keeps_open_dialog,
        }));
        reply
    }
}
