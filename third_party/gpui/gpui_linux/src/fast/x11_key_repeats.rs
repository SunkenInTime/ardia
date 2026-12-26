use std::collections::VecDeque;

use x11rb::{
    connection::Connection as _,
    protocol::{
        Event,
        xinput::{RawKeyReleaseEvent, XIEventMask},
        xproto::{ConnectionExt as _, KeyPressEvent, Keycode, Timestamp},
    },
    xcb_ffi::XCBConnection,
};

use crate::fast::x11_unseen_presses::select;
use crate::linux::get_reply;

const REMEMBERED: usize = 64;

type KeyTime = (Keycode, Timestamp);
type HeldKey = (Keycode, Vec<String>);

#[derive(Default)]
pub(crate) struct KeyRepeats {
    released: Option<KeyTime>,
    repeats: VecDeque<KeyTime>,
    held: Vec<HeldKey>,
    held_as_of: u16,
    older_events_wait_for: u8,
}

fn keys_down(
    xcb: &XCBConnection,
    names: impl Fn(Keycode) -> Vec<String>,
) -> anyhow::Result<(u16, Vec<HeldKey>)> {
    let keymap = get_reply(|| "X11 QueryKeymap failed.", xcb.query_keymap())?;
    let down = (8..=Keycode::MAX)
        .filter(|key| keymap.keys[usize::from(key / 8)] & (1 << (key % 8)) != 0)
        .map(|key| (key, names(key)))
        .filter(|(_, names)| !names.is_empty())
        .collect();
    Ok((keymap.sequence, down))
}

fn is_before(sequence: u16, other: u16) -> bool {
    sequence.wrapping_sub(other) > u16::MAX / 2
}

impl KeyRepeats {
    pub(crate) fn watching() -> Self {
        gpui::watch_key_holds();
        Self::default()
    }

    pub(crate) fn observe(&mut self, event: &Event) {
        match event {
            Event::KeyRelease(release) => self.released = Some((release.detail, release.time)),
            Event::KeyPress(press) => self.pressed((press.detail, press.time)),
            _ => {}
        }
    }

    fn pressed(&mut self, press: KeyTime) {
        if self.released.take() == Some(press) {
            self.repeats.push_back(press);
        }
    }

    pub(crate) fn forget_dispatched(&mut self) {
        let old = self.repeats.len().saturating_sub(REMEMBERED);
        self.repeats.drain(..old);
        self.older_events_wait_for = self.older_events_wait_for.saturating_sub(1);
    }

    pub(crate) fn repeat(&self, press: &KeyPressEvent) -> gpui::NativeRepeat {
        match self.is_repeat(press) {
            true if self.is_from_before_the_closing(press.sequence) => {
                gpui::NativeRepeat::QueuedBeforeAClosing
            }
            is_a_repeat => is_a_repeat.into(),
        }
    }

    fn is_repeat(&self, press: &KeyPressEvent) -> bool {
        self.repeats.contains(&(press.detail, press.time))
    }

    pub(crate) fn window_closed(
        &mut self,
        xcb: &XCBConnection,
        names: impl Fn(Keycode) -> Vec<String>,
    ) -> anyhow::Result<()> {
        let mut watching = !self.held.is_empty();
        let mut snapshot = keys_down(xcb, &names)?;
        if !snapshot.1.is_empty() {
            select(xcb, xcb.setup().roots[0].root, XIEventMask::RAW_KEY_RELEASE)?;
            watching = true;
            snapshot = keys_down(xcb, names)?;
        }
        self.closed_with(snapshot);
        gpui::note_window_closed(self.held_names());
        if watching {
            self.stop_watching_when_all_are_up(xcb)?;
        }
        Ok(())
    }

    fn closed_with(&mut self, (as_of, held): (u16, Vec<HeldKey>)) {
        (self.held_as_of, self.held) = (as_of, held);
        self.older_events_wait_for = 2;
    }

    fn is_from_before_the_closing(&self, sequence: u16) -> bool {
        self.older_events_wait_for > 0 && is_before(sequence, self.held_as_of)
    }

    pub(crate) fn raw_released(
        &mut self,
        release: &RawKeyReleaseEvent,
        xcb: &XCBConnection,
    ) -> anyhow::Result<()> {
        if !self.lets_go(release.detail, release.sequence) {
            return Ok(());
        }
        gpui::note_keys_still_held(&self.held_names());
        self.stop_watching_when_all_are_up(xcb)
    }

    fn lets_go(&mut self, key: u32, sequence: u16) -> bool {
        if self.is_from_before_the_closing(sequence) {
            return false;
        }
        self.held.retain(|(held, _)| u32::from(*held) != key);
        true
    }

    fn held_names(&self) -> Vec<String> {
        let names = self.held.iter().flat_map(|(_, names)| names.clone());
        names.collect()
    }

    fn stop_watching_when_all_are_up(&self, xcb: &XCBConnection) -> anyhow::Result<()> {
        if self.held.is_empty() {
            select(xcb, xcb.setup().roots[0].root, XIEventMask::default())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Event, KeyPressEvent, KeyRepeats, REMEMBERED};

    #[test]
    fn a_press_at_the_time_of_its_own_release_is_a_repeat() {
        let key = |detail, time| KeyPressEvent {
            detail,
            time,
            ..Default::default()
        };
        let mut repeats = KeyRepeats::default();
        let mut press = |released: Option<(u8, u32)>, detail, time| {
            if let Some((detail, time)) = released {
                repeats.observe(&Event::KeyRelease(key(detail, time)));
            }
            let press = key(detail, time);
            repeats.observe(&Event::KeyPress(press));
            repeats.is_repeat(&press)
        };
        assert!(!press(None, 25, 100));
        assert!(press(Some((25, 400)), 25, 400));
        assert!(press(Some((25, 440)), 25, 440));
        assert!(!press(Some((25, 470)), 25, 471), "let go and pressed again");
        assert!(!press(Some((25, 500)), 26, 500), "another key");
        assert!(!press(None, 25, 500));
    }

    #[test]
    fn a_release_from_before_the_window_closed_ends_no_later_hold() {
        for held_as_of in [0, 7, u16::MAX] {
            let mut repeats = KeyRepeats {
                held: vec![(25, vec!["w".to_owned()])],
                held_as_of,
                older_events_wait_for: 2,
                ..Default::default()
            };
            repeats.forget_dispatched();
            assert!(!repeats.lets_go(25, held_as_of.wrapping_sub(1)));
            assert_eq!(repeats.held.len(), 1);
            assert!(repeats.lets_go(24, held_as_of) && repeats.held.len() == 1);
            assert!(repeats.lets_go(25, held_as_of.wrapping_add(1)));
            assert!(repeats.held.is_empty());

            repeats.held = vec![(25, vec!["w".to_owned()])];
            repeats.forget_dispatched();
            assert!(repeats.lets_go(25, held_as_of.wrapping_sub(1)));
            assert!(repeats.held.is_empty(), "a long hold wraps the sequence");
        }
    }

    #[test]
    fn every_repeat_that_waits_in_one_batch_stays_a_repeat() {
        let key = |time| KeyPressEvent {
            detail: 25,
            time,
            ..Default::default()
        };
        let mut repeats = KeyRepeats::default();
        let waiting = 0..3 * REMEMBERED as u32;
        repeats.forget_dispatched();
        for time in waiting.clone() {
            repeats.observe(&Event::KeyRelease(key(time)));
            repeats.observe(&Event::KeyPress(key(time)));
        }
        assert!(waiting.clone().all(|time| repeats.is_repeat(&key(time))));
        repeats.forget_dispatched();
        assert_eq!(repeats.repeats.len(), REMEMBERED);
        assert!(repeats.is_repeat(&key(waiting.end - 1)));
    }

    #[test]
    fn a_repeat_queued_before_a_window_closed_says_so_until_the_queue_is_read() {
        use gpui::NativeRepeat::{No, QueuedBeforeAClosing, Yes};
        for as_of in [0, 7, u16::MAX] {
            let key = |time, sequence| KeyPressEvent {
                detail: 25,
                time,
                sequence,
                ..Default::default()
            };
            let mut repeats = KeyRepeats::default();
            let (older, newer) = (key(400, as_of.wrapping_sub(1)), key(440, as_of));
            for press in [older, newer] {
                repeats.observe(&Event::KeyRelease(press));
                repeats.observe(&Event::KeyPress(press));
            }
            assert_eq!(repeats.repeat(&older), Yes);
            repeats.closed_with((as_of, Vec::new()));
            repeats.forget_dispatched();
            assert_eq!(repeats.repeat(&older), QueuedBeforeAClosing);
            assert_eq!(repeats.repeat(&newer), Yes);
            assert_eq!(repeats.repeat(&key(470, as_of.wrapping_sub(1))), No);
            repeats.forget_dispatched();
            assert_eq!(repeats.repeat(&older), Yes, "a long wait wraps the sequence");
        }
    }
}
