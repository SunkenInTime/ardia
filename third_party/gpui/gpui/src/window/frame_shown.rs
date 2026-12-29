use super::Window;
use std::cell::{Cell, RefCell};

const HELD_FRAMES: u8 = 4;

type Held = Option<(u8, Box<dyn FnMut() -> bool>)>;

#[derive(Default)]
pub(crate) struct PresentHold {
    held: RefCell<Held>,
    missed: Cell<bool>,
}

impl Window {
    #[allow(missing_docs)]
    pub fn frame_on_screen(&self) -> Option<bool> {
        let shown = self.platform_window.frame_on_screen()?;
        Some(shown && !self.needs_present.get() && !self.present_hold.missed.get())
    }

    #[allow(missing_docs)]
    pub fn hold_present_while(&self, held: impl FnMut() -> bool + 'static) {
        let mut hold = self.present_hold.held.borrow_mut();
        let left = hold.as_ref().map_or(HELD_FRAMES, |(left, _)| *left);
        *hold = Some((left, Box::new(held)));
    }

    pub(super) fn holds_present(&self) -> bool {
        let Some((left, mut held)) = self.present_hold.held.take() else {
            return false;
        };
        if left == 0 || !held() {
            return false;
        }
        *self.present_hold.held.borrow_mut() = Some((left - 1, held));
        self.needs_present.set(true);
        true
    }

    pub(super) fn note_present(&self, submitted: bool) {
        self.present_hold.missed.set(!submitted);
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use super::HELD_FRAMES;
    use crate::{EmptyView, RequestFrameOptions, TestAppContext};

    #[gpui::test]
    fn a_frame_the_platform_failed_to_show_is_not_on_screen(cx: &mut TestAppContext) {
        cx.app.borrow_mut().mode = crate::app::GpuiMode::Production;
        let window = cx.add_window(|_, _| EmptyView);
        let platform = cx.test_window(window.into());
        platform.simulate_active_status_change(true);
        platform.set_frame_on_screen(Some(true));
        for (skips, shown) in [(false, true), (true, false), (false, true)] {
            platform.set_skips_draws(skips);
            window
                .update(cx, |_, window, _| window.refresh())
                .expect("window");
            cx.show_next_frame(window.into());
            let seen = window.update(cx, |_, window, _| window.frame_on_screen());
            assert_eq!(seen.expect("window"), Some(shown), "skips draws: {skips}");
        }
    }

    #[gpui::test]
    fn a_held_frame_is_shown_once_released_and_never_held_for_good(cx: &mut TestAppContext) {
        cx.app.borrow_mut().mode = crate::app::GpuiMode::Production;
        let window = cx.add_window(|_, _| EmptyView);
        let platform = cx.test_window(window.into());
        platform.simulate_active_status_change(true);
        let request = || {
            platform.simulate_frame_request(RequestFrameOptions {
                require_presentation: true,
                ..Default::default()
            });
            platform.take_presents()
        };
        request();
        for released_after in 0..=HELD_FRAMES + 2 {
            let asked = Rc::new(Cell::new(0));
            let seen = asked.clone();
            window
                .update(cx, |_, window, _| {
                    window.hold_present_while(move || {
                        seen.set(seen.get() + 1);
                        seen.get() <= released_after
                    });
                    window.refresh();
                })
                .expect("window");
            let held = released_after.min(HELD_FRAMES);
            for _ in 0..held {
                assert_eq!(request(), 0, "held for {released_after}");
                let waits = |window: &crate::Window| window.needs_present.get();
                let waits = window.update(cx, |_, window, _| waits(window));
                assert!(waits.expect("window"), "a held frame is still owed");
            }
            assert_eq!(request(), 1, "shown after {held} held frames");
            assert_eq!(asked.get(), (released_after + 1).min(HELD_FRAMES));
        }
    }
}
