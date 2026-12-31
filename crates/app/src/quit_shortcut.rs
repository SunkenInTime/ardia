use std::time::{Duration, Instant};

use state::commands::Command;
use state::settings::QuitShortcut;
use state::windows::{Toast, ToastKind};
use state::{Action, WindowId};
use ui::quit_shortcut::{HELD, PRESSED};

use crate::coordinator::AppCoordinator;

pub(crate) const HINT_MS: i64 = 2_000;
const HINT_PAINT_SLACK_MS: i64 = 250;
pub(crate) const SECOND_PRESS: Duration = Duration::from_millis(
    (HINT_MS + ui::popovers::toast_motion::LEAVE_MS + HINT_PAINT_SLACK_MS) as u64,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LastHint {
    Gone,
    Unseen,
    Showing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PushedHint {
    window: WindowId,
    toast: u64,
    shown_until: Option<Instant>,
}

impl PushedHint {
    fn state(&self, now: Instant, in_window: bool) -> LastHint {
        match self.shown_until {
            None => LastHint::Unseen,
            Some(until) if in_window && now <= until => LastHint::Showing,
            Some(_) => LastHint::Gone,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct QuitPresses {
    hint: Option<PushedHint>,
}

impl QuitPresses {
    fn push(&mut self, window: WindowId, toast: u64) {
        self.hint = Some(PushedHint {
            window,
            toast,
            shown_until: None,
        });
    }

    fn shown(&mut self, window: &WindowId, toasts: &[u64], now: Instant) -> bool {
        let Some(hint) = &mut self.hint else {
            return false;
        };
        let first =
            hint.shown_until.is_none() && hint.window == *window && toasts.contains(&hint.toast);
        if first {
            hint.shown_until = Some(now + SECOND_PRESS);
        }
        first
    }
}

fn hint(keys: &str, now: i64) -> Toast {
    let message = ui::i18n::tf("Press {keys} again to quit", &[("keys", keys)]);
    let mut toast = ui::popovers::toast::toast(message, ToastKind::Info, None, now);
    toast.expires_at = Some(now + HINT_MS);
    toast
}

impl AppCoordinator {
    pub(crate) fn take_quit_shortcut(&self, command: &str) -> bool {
        match command {
            PRESSED => self.quit_shortcut_pressed(),
            HELD if self.quits_on_a_second_press() => {}
            HELD => self.request_quit_from_user(),
            _ => return false,
        }
        true
    }

    fn quits_on_a_second_press(&self) -> bool {
        self.store()
            .read(|state| state.settings.quit_shortcut() == QuitShortcut::PressTwice)
    }

    pub(crate) fn note_quit_hint_shown(&self, window: &WindowId, toasts: &[u64]) {
        let now = self.clock_now();
        if self.quit_presses.lock().shown(window, toasts, now) {
            telemetry::counts::count("quit_shortcut_hints_shown");
        }
    }

    pub(crate) fn withdraw_quit_hint(&self) -> LastHint {
        let Some(hint) = self.quit_presses.lock().hint.take() else {
            return LastHint::Gone;
        };
        let in_window = self
            .store()
            .snapshot()
            .window(hint.window.as_str())
            .is_some_and(|window| window.chrome.toasts.iter().any(|t| t.id == hint.toast));
        let state = hint.state(self.clock_now(), in_window);
        if in_window {
            self.dispatch_quietly(Action::DismissToast {
                window: hint.window,
                id: hint.toast,
            });
        }
        state
    }

    pub(crate) fn quit_shortcut_pressed(&self) {
        let last = self.withdraw_quit_hint();
        let state = self.store().snapshot();
        let can_hint = last != LastHint::Unseen
            && state.settings.quit_shortcut() == QuitShortcut::PressTwice
            && !self.is_shutting_down()
            && !self.has_key_utility()
            && !self.settings_is_key()
            && self.downloads_in_progress() == 0
            && self.quit_attempt.lock().is_none();
        let hint_in = can_hint
            .then(|| crate::approval_notices::notice_window(&state))
            .flatten()
            .zip(ui::keybindings::hint(&state, Command::Quit.id()));
        let Some((window, keys)) = hint_in else {
            return self.request_quit_from_user();
        };
        if last == LastHint::Showing {
            telemetry::counts::count("quit_shortcut_second_presses");
            return self.request_quit();
        }
        let toast = hint(&keys, state::store::now_ms());
        self.quit_presses.lock().push(window.clone(), toast.id);
        if self
            .dispatch_quietly(Action::PushToast { window, toast })
            .is_none()
        {
            self.request_quit_from_user();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Step {
        Press,
        HintPaints,
        HintLeaves,
        ShortWait,
        WaitForTheHint,
    }

    const STEPS: [Step; 5] = [
        Step::Press,
        Step::HintPaints,
        Step::HintLeaves,
        Step::ShortWait,
        Step::WaitForTheHint,
    ];
    const SHORT_WAIT: Duration = Duration::from_millis(1_000);

    fn expected(steps: &[Step]) -> LastHint {
        let Some(pushed) = steps.iter().rposition(|step| *step == Step::Press) else {
            return LastHint::Gone;
        };
        let since = &steps[pushed + 1..];
        let left = since.iter().position(|step| *step == Step::HintLeaves);
        let painted = since.iter().position(|step| *step == Step::HintPaints);
        let Some(painted) = painted.filter(|at| left.is_none_or(|left| *at < left)) else {
            return LastHint::Unseen;
        };
        let waited: Duration = since[painted..]
            .iter()
            .map(|step| match step {
                Step::ShortWait => SHORT_WAIT,
                Step::WaitForTheHint => SECOND_PRESS,
                _ => Duration::ZERO,
            })
            .sum();
        if left.is_none() && waited <= SECOND_PRESS {
            LastHint::Showing
        } else {
            LastHint::Gone
        }
    }

    #[test]
    fn only_a_hint_that_was_seen_and_still_shows_confirms_in_every_order_of_steps() {
        const LENGTH: u32 = 7;
        let start = Instant::now();
        let window = WindowId::from("w");
        for plan in 0..STEPS.len().pow(LENGTH) {
            let mut presses = QuitPresses::default();
            let mut in_window = None;
            let mut now = start;
            let mut done = Vec::with_capacity(LENGTH as usize);
            for at in 0..LENGTH {
                let step = STEPS[plan / STEPS.len().pow(at) % STEPS.len()];
                match step {
                    Step::Press => {
                        let toast = u64::from(at);
                        presses.push(window.clone(), toast);
                        in_window = Some(toast);
                    }
                    Step::HintPaints => {
                        let painted: Vec<u64> = in_window.into_iter().collect();
                        presses.shown(&window, &painted, now);
                    }
                    Step::HintLeaves => in_window = None,
                    Step::ShortWait => now += SHORT_WAIT,
                    Step::WaitForTheHint => now += SECOND_PRESS,
                }
                done.push(step);
                let state = presses.hint.as_ref().map_or(LastHint::Gone, |hint| {
                    hint.state(now, in_window == Some(hint.toast))
                });
                assert_eq!(state, expected(&done), "{done:?}");
            }
        }
    }

    #[test]
    fn only_the_hints_own_window_and_toast_count_as_seeing_it() {
        let now = Instant::now();
        for (window, toasts, state) in [
            ("w", vec![7], LastHint::Showing),
            ("w", vec![6, 7], LastHint::Showing),
            ("w", vec![6], LastHint::Unseen),
            ("other", vec![7], LastHint::Unseen),
        ] {
            let mut presses = QuitPresses::default();
            presses.push(WindowId::from("w"), 7);
            let window_id = WindowId::from(window);
            let first = presses.shown(&window_id, &toasts, now);
            assert_eq!(first, state == LastHint::Showing, "{window} {toasts:?}");
            assert!(!presses.shown(&window_id, &toasts, now), "counted once");
            let hint = presses.hint.expect("a hint");
            assert_eq!(hint.state(now, true), state, "{window} {toasts:?}");
        }
    }

    #[test]
    fn the_hint_names_the_shortcut_and_shows_for_two_seconds() {
        let toast = hint("⌘Q", 7);
        assert_eq!(toast.message, "Press ⌘Q again to quit");
        assert_eq!(toast.kind, ToastKind::Info);
        assert_eq!(toast.action, None);
        assert_eq!(toast.expires_at, Some(7 + HINT_MS));
    }
}
