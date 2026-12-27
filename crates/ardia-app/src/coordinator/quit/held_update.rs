use super::AppCoordinator;

impl AppCoordinator {
    pub(crate) fn drop_held_update_off_channel(&self, channel: ardia_ui::host::UpdateChannel) {
        self.drop_held_update_if(
            |_, held| held.channel() != channel,
            "the update channel changed",
        );
    }

    pub(crate) fn show_update_notice(&self, message: String) -> bool {
        const NOTICE_MS_PER_CHARACTER: i64 = 60;
        const SHORTEST_NOTICE_MS: i64 = 10_000;
        let state = self.store().snapshot();
        let Some(window) = crate::approval_notices::notice_window(&state) else {
            return false;
        };
        let now = ardia_state::store::now_ms();
        let reading_time = message.chars().count() as i64 * NOTICE_MS_PER_CHARACTER;
        self.dispatch_quietly(ardia_state::Action::PushToast {
            window,
            toast: ardia_state::windows::Toast {
                id: ardia_ui::popovers::toast::next_toast_id(),
                kind: ardia_state::windows::ToastKind::Error,
                message,
                action: None,
                icon: None,
                created_at: now,
                expires_at: Some(now + reading_time.max(SHORTEST_NOTICE_MS)),
            },
        });
        true
    }
}
