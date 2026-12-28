use std::sync::Arc;

use ardia_state::TabId;
use gpui::accesskit::Action;
use gpui::{App, Div, Stateful, StatefulInteractiveElement, Window};

use super::mini_player::now_ms;
use super::session::{MediaAction, SKIP_SECONDS, format_time};
use crate::host::{HostCommand, UiHost};
use crate::primitives::a11y::Accessible;
use crate::primitives::controls::Slider;

#[derive(Clone)]
pub(super) struct Seeker {
    host: Arc<dyn UiHost>,
    tab: TabId,
    duration: f64,
}

impl Seeker {
    pub(super) fn new(host: &Arc<dyn UiHost>, tab: &TabId, duration: f64) -> Self {
        Self {
            host: Arc::clone(host),
            tab: tab.clone(),
            duration,
        }
    }

    fn to(&self, seconds: f64, duration: f64, window: &mut Window) {
        self.host.send(HostCommand::Media(
            self.tab.clone(),
            MediaAction::SeekTo(seconds.min(duration).max(0.0)),
        ));
        window.refresh();
    }

    fn by(&self, seconds: f64, window: &mut Window) {
        if let Some(session) = self.host.media_session(&self.tab) {
            let now = session.now;
            let duration = now.duration.unwrap_or(f64::INFINITY);
            self.to(now.position_at(now_ms()) + seconds, duration, window);
        }
    }

    pub(super) fn bar(self, key: &str, position: f64) -> Stateful<Div> {
        let bar = Slider::custom_track(
            format!("seek:{key}").into(),
            "Playback position",
            format_time(position),
        );
        if !self.duration.is_finite() || self.duration <= 0.0 {
            return bar;
        }
        let (seeker, ahead, back) = (self.clone(), self.clone(), self);
        bar.a11y_amount(
            position,
            0.0..=ahead.duration,
            format_time,
            seconds_in,
            Some(move |seconds: f64, window: &mut Window, _: &mut App| {
                seeker.to(seconds, seeker.duration, window);
            }),
        )
        .aria_numeric_value_step(SKIP_SECONDS)
        .on_a11y_action(Action::Increment, move |_, window, _| {
            ahead.by(SKIP_SECONDS, window);
        })
        .on_a11y_action(Action::Decrement, move |_, window, _| {
            back.by(-SKIP_SECONDS, window);
        })
    }
}

fn seconds_in(time: &str) -> Option<f64> {
    let parts: Vec<&str> = time.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    parts.into_iter().try_fold(0.0, |total, part| {
        let number: f64 = part.parse().ok()?;
        (number.is_finite() && number >= 0.0).then_some(total * 60.0 + number)
    })
}

#[cfg(test)]
mod tests {
    use super::seconds_in;
    use crate::media::session::format_time;

    #[test]
    fn a_time_reads_back_as_the_seconds_it_shows() {
        for seconds in [0.0, 9.0, 60.0, 83.0, 3599.0, 3600.0, 45296.0] {
            assert_eq!(seconds_in(&format_time(seconds)), Some(seconds));
        }
        assert_eq!(seconds_in(" 90 "), Some(90.0));
        for text in ["", "soon", "2:", "-1:00", "1:2:3:4", "NaN", "inf"] {
            assert_eq!(seconds_in(text), None, "{text:?}");
        }
    }
}
