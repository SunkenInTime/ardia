use x11rb::{
    protocol::{
        xinput::{self, ConnectionExt as _},
        xproto,
    },
    xcb_ffi::XCBConnection,
};

use crate::fast::click_count::ClickCount;
use crate::linux::{XINPUT_ALL_DEVICE_GROUPS, check_reply};

pub(crate) const WHEEL_BUTTONS: std::ops::RangeInclusive<u32> = 4..=7;

#[derive(Default)]
pub(crate) struct UnseenPresses {
    raw_since_dispatch: u32,
}

pub(crate) fn select(
    xcb: &XCBConnection,
    root: xproto::Window,
    also: xinput::XIEventMask,
) -> anyhow::Result<()> {
    check_reply(
        || "X11 XiSelectEvents for raw events failed.",
        xcb.xinput_xi_select_events(
            root,
            &[xinput::EventMask {
                deviceid: XINPUT_ALL_DEVICE_GROUPS,
                mask: vec![xinput::XIEventMask::RAW_BUTTON_PRESS | also],
            }],
        ),
    )
}

impl UnseenPresses {
    pub(crate) fn raw_pressed(&mut self, detail: u32) {
        if !WHEEL_BUTTONS.contains(&detail) {
            self.raw_since_dispatch = self.raw_since_dispatch.saturating_add(1);
        }
    }

    pub(crate) fn dispatching(&mut self, clicks: &mut ClickCount) {
        if self.raw_since_dispatch > 1 {
            clicks.interrupt();
        }
        self.raw_since_dispatch = 0;
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::{MouseButton, point, px};

    use super::UnseenPresses;
    use crate::fast::click_count::ClickCount;

    const LEFT: u32 = 1;
    const WHEEL_DOWN: u32 = 5;

    fn clicks_at(start: Instant) -> (ClickCount, impl Fn(u64) -> Instant) {
        (ClickCount::new(start), move |ms| {
            start + Duration::from_millis(ms)
        })
    }

    #[test]
    fn a_press_gpui_never_saw_breaks_the_pair_whichever_event_comes_first() {
        let bar = point(px(40.0), px(10.0));
        let (mut clicks, at) = clicks_at(Instant::now());
        let mut unseen = UnseenPresses::default();
        unseen.raw_pressed(LEFT);
        unseen.dispatching(&mut clicks);
        assert_eq!(clicks.press(MouseButton::Left, bar, at(0)), 1);
        unseen.raw_pressed(LEFT);
        unseen.raw_pressed(LEFT);
        unseen.dispatching(&mut clicks);
        assert_eq!(clicks.press(MouseButton::Left, bar, at(150)), 1);

        let (mut clicks, at) = clicks_at(Instant::now());
        let mut unseen = UnseenPresses::default();
        unseen.dispatching(&mut clicks);
        assert_eq!(clicks.press(MouseButton::Left, bar, at(0)), 1);
        unseen.raw_pressed(LEFT);
        unseen.raw_pressed(LEFT);
        unseen.dispatching(&mut clicks);
        assert_eq!(clicks.press(MouseButton::Left, bar, at(150)), 1);
    }

    #[test]
    fn a_double_click_gpui_saw_whole_still_pairs_whichever_event_comes_first() {
        let bar = point(px(40.0), px(10.0));
        let (mut clicks, at) = clicks_at(Instant::now());
        let mut unseen = UnseenPresses::default();
        for (ms, expected) in [(0, 1), (150, 2)] {
            unseen.raw_pressed(LEFT);
            unseen.dispatching(&mut clicks);
            assert_eq!(clicks.press(MouseButton::Left, bar, at(ms)), expected);
        }

        let (mut clicks, at) = clicks_at(Instant::now());
        let mut unseen = UnseenPresses::default();
        for (ms, expected) in [(0, 1), (150, 2)] {
            unseen.dispatching(&mut clicks);
            assert_eq!(clicks.press(MouseButton::Left, bar, at(ms)), expected);
            unseen.raw_pressed(LEFT);
        }
    }

    #[test]
    fn wheel_clicks_between_two_presses_never_break_the_pair() {
        let bar = point(px(40.0), px(10.0));
        let (mut clicks, at) = clicks_at(Instant::now());
        let mut unseen = UnseenPresses::default();
        unseen.raw_pressed(LEFT);
        unseen.dispatching(&mut clicks);
        assert_eq!(clicks.press(MouseButton::Left, bar, at(0)), 1);
        unseen.raw_pressed(WHEEL_DOWN);
        unseen.raw_pressed(WHEEL_DOWN);
        unseen.raw_pressed(LEFT);
        unseen.dispatching(&mut clicks);
        assert_eq!(clicks.press(MouseButton::Left, bar, at(150)), 2);
    }
}
