use ardia_state::{Action, WindowId};
use gpui::{Context, KeyDownEvent, Window};

use super::LittleArdiaWindowView;

impl LittleArdiaWindowView {
    pub(super) fn sync_toast_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toast_focus
            .sync(&self.state, &self.window_id, &self.focus, window, cx);
        self.toast_focus_changed(window, cx);
    }

    pub(super) fn toast_focus_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(msg) = self.toast_focus.hold_change(&self.toast_hold, window) {
            self.handle(msg, window, cx);
        }
    }

    pub(super) fn tab_into_toast(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(back) = crate::popovers::toast::plain_tab(event) {
            let (state, own, root) = (&self.state, &self.window_id, &self.focus);
            if self.toast_focus.step(back, state, own, root, window, cx) {
                self.toast_focus_changed(window, cx);
            }
        }
    }

    pub(super) fn schedule_toasts(&mut self, cx: &mut Context<Self>) {
        let Some(little) = self.state.window(self.window_id.as_str()) else {
            return;
        };
        let toasts = little.chrome.toasts.clone();
        self.toast_timers.schedule(
            &self.state,
            &self.host,
            &self.window_id,
            &toasts,
            &mut self.toast_hold,
            &mut self.toast_stack,
            Self::toast_deadline_reached,
            cx,
        );
    }

    fn toast_deadline_reached(&mut self, window: WindowId, id: u64, cx: &mut Context<Self>) {
        self.toast_timers.deadline_reached(
            &self.state,
            &self.host,
            window,
            id,
            &mut self.toast_hold,
            &mut self.toast_stack,
            Self::toast_deadline_reached,
            Self::toast_left,
            cx,
        );
    }

    pub(super) fn toast_left(&mut self, window: WindowId, id: u64, cx: &mut Context<Self>) {
        self.toast_timers.left(
            &self.state,
            &self.host,
            window,
            id,
            &mut self.toast_hold,
            &mut self.toast_stack,
            Self::toast_deadline_reached,
            Self::toast_left,
            cx,
        );
    }

    #[cfg(test)]
    pub(crate) fn toast_kept_by_focus(&self) -> Option<u64> {
        self.toast_hold.focused
    }

    #[cfg(test)]
    pub(crate) fn toast_leaving_since(&self, id: u64) -> Option<i64> {
        self.toast_stack.leaving_since(id)
    }

    pub(super) fn dismiss_toast(&self, id: u64) {
        self.host.dispatch(Action::DismissToast {
            window: self.window_id.clone(),
            id,
        });
    }
}
