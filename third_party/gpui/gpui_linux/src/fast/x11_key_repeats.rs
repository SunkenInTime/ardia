use std::collections::VecDeque;

use x11rb::{
    connection::Connection as _,
    protocol::{
        Event,
        xinput::{RawKeyReleaseEvent, XIEventMask},
        xproto::{ConnectionExt as _, KeyPressEvent, KeyReleaseEvent, Keycode, Timestamp},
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
    pub(crate) waiting: WaitingRelease,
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

#[derive(Default)]
pub(crate) struct WaitingRelease {
    release: Option<KeyReleaseEvent>,
    asked_server: bool,
    went_down: Option<KeyTime>,
}

impl WaitingRelease {
    pub(crate) fn next_event<E>(
        &mut self,
        poll: impl Fn() -> Result<Option<Event>, E>,
        sync_with_server: impl FnOnce(),
    ) -> Result<Option<Event>, E> {
        let next = poll()?;
        if next.is_some() || self.release.is_none() || self.asked_server {
            return Ok(next);
        }
        self.asked_server = true;
        sync_with_server();
        poll()
    }

    pub(crate) fn wait(&mut self, release: KeyReleaseEvent) {
        self.release = Some(release);
        self.asked_server = false;
    }

    pub(crate) fn take(&mut self) -> Option<Event> {
        self.release.take().map(Event::KeyRelease)
    }

    pub(crate) fn take_before(&mut self, press: &KeyPressEvent) -> Option<Event> {
        let release = self.release.take();
        let is_fake = release.is_some_and(|release| self.is_fake(&release, press));
        if !is_fake {
            self.went_down = Some((press.detail, press.time));
        }
        release.filter(|_| !is_fake).map(Event::KeyRelease)
    }

    fn is_fake(&self, release: &KeyReleaseEvent, press: &KeyPressEvent) -> bool {
        let is_close = if self.asked_server {
            (press.time, press.event) == (release.time, release.event)
        } else {
            press.time.saturating_sub(release.time) <= 20
        };
        let just_went_down = self.went_down == Some((release.detail, release.time));
        release.detail == press.detail && is_close && !just_went_down
    }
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
        self.held
            .iter()
            .flat_map(|(_, names)| names)
            .cloned()
            .collect()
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
    use super::{Event, KeyPressEvent, KeyRepeats, REMEMBERED, WaitingRelease};
    use std::cell::{Cell, RefCell};
    use x11rb::protocol::xproto::ExposeEvent;

    fn key(detail: u8, time: u32) -> KeyPressEvent {
        KeyPressEvent {
            detail,
            time,
            ..Default::default()
        }
    }

    #[test]
    fn a_waiting_release_asks_once_for_what_the_server_sent_after_it() {
        let time = |event: Option<Event>| match event {
            Some(Event::KeyPress(press)) => Some(press.time),
            _ => None,
        };
        for (arrived, on_the_way) in (0..4).flat_map(|a| (0..4).map(move |b| (a, b))) {
            for waits in [false, true] {
                let read = RefCell::new((0..arrived).collect::<Vec<u32>>());
                let syncs = Cell::new(0);
                let mut waiting = WaitingRelease::default();
                if waits {
                    waiting.wait(key(65, 0));
                }
                let next = waiting.next_event(
                    || {
                        let mut read = read.borrow_mut();
                        let any = !read.is_empty();
                        Ok::<_, ()>(any.then(|| Event::KeyPress(key(65, read.remove(0)))))
                    },
                    || {
                        syncs.set(syncs.get() + 1);
                        read.borrow_mut().extend(0..on_the_way);
                    },
                );
                let asks = waits && arrived == 0;
                let any = arrived > 0 || asks && on_the_way > 0;
                assert_eq!(time(next.unwrap()), any.then_some(0));
                assert_eq!(syncs.get(), u32::from(asks), "{arrived} {on_the_way}");
                assert_eq!(waiting.take().is_some(), waits);
            }
        }
        let mut waiting = WaitingRelease::default();
        waiting.wait(key(65, 0));
        let broken = waiting.next_event(|| Err("gone"), || panic!("no server"));
        assert_eq!(broken.err(), Some("gone"));
    }

    #[test]
    fn a_redraw_after_asking_does_not_make_it_ask_again() {
        let unread = RefCell::new(Vec::new());
        let syncs = Cell::new(0);
        let mut waiting = WaitingRelease::default();
        for release in 1..4 {
            waiting.wait(key(65, release));
            let mut next = || {
                let read = waiting.next_event(
                    || Ok::<_, ()>(unread.borrow_mut().pop()),
                    || {
                        syncs.set(syncs.get() + 1);
                        let redraw = Event::Expose(ExposeEvent::default());
                        unread.borrow_mut().push(redraw);
                    },
                );
                read.unwrap()
            };
            assert!(matches!(next(), Some(Event::Expose(_))));
            assert!(next().is_none());
            assert!(next().is_none());
            assert_eq!(syncs.get(), release);
        }
    }

    fn is_fake(waiting: &mut WaitingRelease, press: KeyPressEvent, late: bool) -> bool {
        let server_sent = Cell::new(!late);
        let read = waiting.next_event(
            || Ok::<_, ()>(server_sent.get().then_some(Event::KeyPress(press))),
            || server_sent.set(true),
        );
        assert!(read.unwrap().is_some());
        waiting.take_before(&press).is_none()
    }

    #[test]
    fn a_key_let_go_in_the_millisecond_it_went_down_comes_up() {
        for start in [100, u32::MAX - 2] {
            for steps in 0..1 << 16 {
                let mut waiting = WaitingRelease::default();
                assert!(waiting.take_before(&key(65, start)).is_none());
                let (mut time, mut went_down, mut known) = (start, start, start);
                for at in 0..4 {
                    let [repeats, held, gap, late] =
                        [1, 2, 4, 8].map(|bit| (steps >> (4 * at)) & bit != 0);
                    let is_later = held || repeats && time == went_down;
                    let up = time.wrapping_add(u32::from(is_later));
                    time = up.wrapping_add(u32::from(gap && !repeats));
                    waiting.wait(key(65, up));
                    let comes_up = !is_fake(&mut waiting, key(65, time), late);
                    let expected = !repeats && (up == known || gap && late);
                    assert_eq!(comes_up, expected, "{start} {steps:x} {at}");
                    if !repeats {
                        went_down = time;
                    }
                    if expected {
                        known = time;
                    }
                }
            }
        }
    }

    #[test]
    fn a_release_is_fake_by_its_time_and_by_how_its_press_was_read() {
        for after in 0..40 {
            for (late, latest) in [(false, 20), (true, 0)] {
                let mut waiting = WaitingRelease::default();
                waiting.wait(key(65, 100));
                let same_key = is_fake(&mut waiting, key(65, 100 + after), late);
                assert_eq!(same_key, after <= latest, "{after} {late}");
                waiting.wait(key(65, 100));
                assert!(!is_fake(&mut waiting, key(36, 100 + after), late));
                waiting.wait(key(65, 101 + after));
                let older_press = is_fake(&mut waiting, key(65, 100), late);
                assert_eq!(older_press, !late);
                let in_another_window = KeyPressEvent {
                    event: 7,
                    ..key(65, 130)
                };
                waiting.wait(key(65, 130));
                assert_eq!(is_fake(&mut waiting, in_another_window, late), !late);
                waiting.wait(key(65, 150));
                assert!(is_fake(&mut waiting, key(65, 150), true));
                waiting.wait(key(65, 200));
                let next_pair = is_fake(&mut waiting, key(65, 200 + after), false);
                assert_eq!(next_pair, after <= 20, "asking counts for one release");
            }
        }
    }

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
            assert_eq!(
                repeats.repeat(&older),
                Yes,
                "a long wait wraps the sequence"
            );
        }
    }
}
