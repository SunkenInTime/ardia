use x11rb::{
    connection::Connection,
    errors::ReplyError,
    protocol::{
        Event,
        xproto::{Atom, AtomEnum, PropMode, Timestamp, Window},
    },
    wrapper::ConnectionExt as _,
};

use super::{x11_unfocused_open::Opening, x11_unseen_presses::WHEEL_BUTTONS};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LastPress(Option<Press>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Press {
    window: Window,
    time: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OpeningPress(Timestamp);

impl LastPress {
    pub(crate) fn heard(&mut self, event: &Event) {
        match event {
            Event::KeyPress(press) => self.pressed(press.event, press.time),
            Event::XinputButtonPress(press) if !WHEEL_BUTTONS.contains(&press.detail) => {
                self.pressed(press.event, press.time)
            }
            Event::FocusOut(lost) => self.lost_keys(lost.event),
            _ => {}
        }
    }

    fn pressed(&mut self, window: Window, time: Timestamp) {
        self.0 = (time != x11rb::CURRENT_TIME).then_some(Press { window, time });
    }

    fn lost_keys(&mut self, window: Window) {
        self.0 = self.0.filter(|press| press.window != window);
    }

    pub(crate) fn opening(
        self,
        opening: Opening,
        has_keys: Option<Window>,
    ) -> Option<OpeningPress> {
        let press = self.0.filter(|press| has_keys == Some(press.window))?;
        (opening.focus && !opening.popup).then_some(OpeningPress(press.time))
    }
}

impl OpeningPress {
    pub(crate) fn before_map(
        self,
        xcb: &impl Connection,
        window: Window,
        user_time: Atom,
    ) -> Result<(), ReplyError> {
        xcb.change_property32(
            PropMode::REPLACE,
            window,
            user_time,
            AtomEnum::CARDINAL,
            &[self.0],
        )?
        .check()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use x11rb::protocol::{xinput, xproto};

    const BROWSER: Window = 1;
    const SETTINGS: Window = 2;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Step {
        Key,
        Button,
        Wheel,
        UntimedKey,
        KeysArrive,
        KeysGoToThePage,
        KeysLeave,
    }
    use Step::*;

    const STEPS: [Step; 7] = [
        Key,
        Button,
        Wheel,
        UntimedKey,
        KeysArrive,
        KeysGoToThePage,
        KeysLeave,
    ];

    fn event((step, event): (Step, Window), time: Timestamp) -> Event {
        let key = |time| {
            Event::KeyPress(xproto::KeyPressEvent {
                time,
                event,
                ..Default::default()
            })
        };
        let button = |detail| {
            Event::XinputButtonPress(xinput::ButtonPressEvent {
                time,
                event,
                detail,
                ..Default::default()
            })
        };
        let focus = |detail| xproto::FocusInEvent {
            event,
            detail,
            ..Default::default()
        };
        match step {
            Key => key(time),
            Button => button(1),
            Wheel => button(5),
            UntimedKey => key(x11rb::CURRENT_TIME),
            KeysArrive => Event::FocusIn(focus(xproto::NotifyDetail::NONLINEAR)),
            KeysGoToThePage => Event::FocusOut(focus(xproto::NotifyDetail::INFERIOR)),
            KeysLeave => Event::FocusOut(focus(xproto::NotifyDetail::NONLINEAR)),
        }
    }

    fn expected(
        steps: &[(Step, Window)],
        times: &[Timestamp],
        has_keys: Option<Window>,
    ) -> Option<Timestamp> {
        let holder = has_keys?;
        let last = steps
            .iter()
            .rposition(|(step, _)| [Key, Button, UntimedKey].contains(step))?;
        let made_there = steps[last].1 == holder && steps[last].0 != UntimedKey;
        let left = steps[last..].iter().any(|&(step, window)| {
            window == holder && [KeysGoToThePage, KeysLeave].contains(&step)
        });
        (made_there && !left).then_some(times[last])
    }

    #[test]
    fn a_window_gets_the_time_of_the_press_made_in_the_window_that_kept_the_keyboard() {
        const LONGEST: u32 = 5;
        let count = STEPS.len() * 2;
        for length in 0..=LONGEST {
            for path in 0..count.pow(length) {
                let steps = (0..length)
                    .map(|at| {
                        let step = path / count.pow(at) % count;
                        (STEPS[step / 2], [BROWSER, SETTINGS][step % 2])
                    })
                    .collect::<Vec<_>>();
                let times = (0..length)
                    .map(|at| (u32::MAX - 1).wrapping_add(at * 3))
                    .collect::<Vec<_>>();
                let mut last = LastPress::default();
                for (step, time) in steps.iter().zip(&times) {
                    last.heard(&event(*step, *time));
                }
                for has_keys in [None, Some(BROWSER), Some(SETTINGS)] {
                    let time = expected(&steps, &times, has_keys).map(OpeningPress);
                    for (focus, popup, floating) in
                        (0..8).map(|bits| (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0))
                    {
                        let opening = Opening {
                            focus,
                            popup,
                            floating,
                        };
                        assert_eq!(
                            last.opening(opening, has_keys),
                            time.filter(|_| focus && !popup),
                            "{opening:?} after {steps:?} with the keyboard in {has_keys:?}"
                        );
                    }
                }
            }
        }
    }
}
