use serde_json::Value;

use super::session::{MediaCommand, NowPlaying};

const SEEK_ACTIONS: [&str; 3] = ["seekto", "seekforward", "seekbackward"];

pub fn by(now: &mut NowPlaying, seconds: f64, now_ms: f64) -> Option<MediaCommand> {
    if now.skips == Skips::GoNowhere {
        return None;
    }
    if let Some(length) = now.duration {
        now.position = (now.position_at(now_ms) + seconds).clamp(0.0, length.max(0.0));
        now.timestamp = now_ms;
    }
    Some(MediaCommand::SeekBy(seconds))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Skips {
    #[default]
    Move,
    GoNowhere,
}

impl Skips {
    pub fn of(endless: Option<&Value>, duration: Option<f64>, actions: &[String]) -> Skips {
        let engine_can_seek = || {
            SEEK_ACTIONS
                .iter()
                .all(|seek| actions.iter().any(|action| action == seek))
        };
        let nowhere = endless
            .and_then(Value::as_bool)
            .unwrap_or_else(|| duration.is_none() && !engine_can_seek());
        if nowhere {
            Skips::GoNowhere
        } else {
            Skips::Move
        }
    }
}

#[cfg(test)]
mod tests {
    use ardia_state::{BrowserState, TabId};
    use serde_json::{Value, json};

    use crate::media::session::{MediaAction, MediaBook, MediaCommand, NowPlaying};

    fn pressed(
        duration: Value,
        actions: &[&str],
        action: MediaAction,
    ) -> (Option<MediaCommand>, f64) {
        pressed_when(Value::Null, duration, actions, action)
    }

    fn pressed_when(
        endless: Value,
        duration: Value,
        actions: &[&str],
        action: MediaAction,
    ) -> (Option<MediaCommand>, f64) {
        let mut book = MediaBook::default();
        let tab = TabId::from("t1");
        let report = NowPlaying::sanitized(&json!({
            "title": "Channel",
            "playbackState": "paused",
            "position": 60.0,
            "duration": duration,
            "endless": endless,
            "timestamp": 1000.0,
            "hasVideo": true,
            "actions": actions,
            "controllable": true,
        }));
        book.apply(&BrowserState::default(), &tab, report, 1000.0);
        let command = book.action(&tab, action, 1000.0);
        (command, book.session(&tab).unwrap().now.position)
    }

    #[test]
    fn a_skip_on_a_live_stream_asks_the_page_for_nothing_and_keeps_the_time() {
        for actions in [
            &["play", "pause", "stop"][..],
            &["play", "pause", "seekto"],
            &["play", "pause", "seekforward", "seekbackward"],
        ] {
            for action in [MediaAction::Back, MediaAction::Ahead] {
                assert_eq!(pressed(Value::Null, actions, action), (None, 60.0));
            }
        }
    }

    #[test]
    fn a_skip_still_moves_recorded_video_and_a_live_one_with_a_rewindable_timeline() {
        for actions in [&["play", "pause"][..], &["seekbackward"], &[]] {
            assert_eq!(
                pressed(json!(3600.0), actions, MediaAction::Back),
                (Some(MediaCommand::SeekBy(-15.0)), 45.0)
            );
            assert_eq!(
                pressed(json!(3600.0), actions, MediaAction::Ahead),
                (Some(MediaCommand::SeekBy(15.0)), 75.0)
            );
        }
    }

    #[test]
    fn without_a_length_the_page_decides_on_the_skip_and_the_time_waits_for_its_report() {
        let engine_seeks = ["play", "pause", "seekto", "seekforward", "seekbackward"];
        assert_eq!(
            pressed(Value::Null, &engine_seeks, MediaAction::Ahead),
            (Some(MediaCommand::SeekBy(15.0)), 60.0)
        );
    }

    #[test]
    fn a_page_that_says_whether_its_stream_is_endless_is_believed() {
        let every_seek = ["seekto", "seekforward", "seekbackward"];
        for duration in [Value::Null, json!(90.0)] {
            assert_eq!(
                pressed_when(json!(true), duration, &every_seek, MediaAction::Back),
                (None, 60.0)
            );
        }
        assert_eq!(
            pressed_when(
                json!(false),
                Value::Null,
                &["seekbackward"],
                MediaAction::Back
            ),
            (Some(MediaCommand::SeekBy(-15.0)), 60.0)
        );
    }

    #[test]
    fn a_live_stream_with_tracks_still_changes_track_and_plays() {
        let tracks = ["nexttrack", "previoustrack"];
        assert_eq!(
            pressed(Value::Null, &tracks, MediaAction::Ahead).0,
            Some(MediaCommand::Next)
        );
        assert_eq!(
            pressed(Value::Null, &[], MediaAction::Toggle).0,
            Some(MediaCommand::Toggle)
        );
    }
}
