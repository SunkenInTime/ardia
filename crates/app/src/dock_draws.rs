use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::host_window::SLIDE_RECHECK;

pub const LONGEST_WAIT: Duration = Duration::from_secs(1);

pub type Later = fn(Duration, Box<dyn FnOnce() + Send>);

#[derive(Default)]
pub struct DockDraws(AtomicU64);

impl DockDraws {
    pub const fn new() -> Self {
        DockDraws(AtomicU64::new(0))
    }

    pub fn begin(&self) -> u64 {
        self.0.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn is_latest(&self, draw: u64) -> bool {
        self.0.load(Ordering::Acquire) == draw
    }

    pub fn draw_once_still(
        &'static self,
        draw: u64,
        waited: Duration,
        later: Later,
        sliding: impl Fn() -> bool + Send + 'static,
        show: impl FnOnce() + Send + 'static,
    ) {
        if !self.is_latest(draw) {
            return;
        }
        if waited >= LONGEST_WAIT || !sliding() {
            return show();
        }
        let look_again =
            move || self.draw_once_still(draw, waited + SLIDE_RECHECK, later, sliding, show);
        later(SLIDE_RECHECK, Box::new(look_again));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const LOOK_AGAIN: u64 = SLIDE_RECHECK.as_millis() as u64;
    const SLIDE: u64 = 250;

    #[derive(Clone, Copy)]
    enum Event {
        Slide(u64),
        Follow(&'static str),
        Pick(&'static str),
        Hide,
        Quit,
    }

    type Timer = (u64, Box<dyn FnOnce() + Send>);

    thread_local! {
        static NOW: Cell<u64> = const { Cell::new(0) };
        static SLIDING_UNTIL: Cell<u64> = const { Cell::new(0) };
        static TIMERS: RefCell<Vec<Timer>> = const { RefCell::new(Vec::new()) };
        static DRAWN: RefCell<Vec<(u64, &'static str)>> = const { RefCell::new(Vec::new()) };
    }

    fn later(by: Duration, look: Box<dyn FnOnce() + Send>) {
        let at = NOW.get() + by.as_millis() as u64;
        TIMERS.with_borrow_mut(|timers| timers.push((at, look)));
    }

    fn dock(events: &[(u64, Event)]) -> Vec<(u64, &'static str)> {
        let draws: &'static DockDraws = Box::leak(Box::default());
        let mut events = events.to_vec();
        SLIDING_UNTIL.set(0);
        TIMERS.take();
        DRAWN.take();
        for now in 0..2_000 {
            NOW.set(now);
            while events.first().is_some_and(|(at, _)| *at == now) {
                let (icon, waits) = match events.remove(0).1 {
                    Event::Slide(lasts) => {
                        SLIDING_UNTIL.set(now.saturating_add(lasts));
                        continue;
                    }
                    Event::Hide => {
                        SLIDING_UNTIL.set(0);
                        continue;
                    }
                    Event::Quit => return DRAWN.take(),
                    Event::Follow(icon) => (icon, true),
                    Event::Pick(icon) => (icon, false),
                };
                let draw = draws.begin();
                let start = move || {
                    let sliding = move || waits && NOW.get() < SLIDING_UNTIL.get();
                    let show = move || DRAWN.with_borrow_mut(|drawn| drawn.push((NOW.get(), icon)));
                    draws.draw_once_still(draw, Duration::ZERO, later, sliding, show);
                };
                later(Duration::ZERO, Box::new(start));
            }
            let due = |timer: &mut Timer| timer.0 <= now;
            let due: Vec<_> = TIMERS.with_borrow_mut(|timers| timers.extract_if(.., due).collect());
            for (_, look) in due {
                look();
            }
        }
        assert!(TIMERS.take().is_empty(), "no icon waits forever");
        DRAWN.take()
    }

    use Event::{Follow, Hide, Pick, Quit, Slide};

    #[test]
    fn a_dock_icon_drawn_off_the_main_thread_never_replaces_a_newer_one() {
        let draws = DockDraws::new();
        let tinted = draws.begin();
        assert!(draws.is_latest(tinted));
        let picked = draws.begin();
        assert!(
            !draws.is_latest(tinted),
            "a slow tinted draw that lands after a newer pick is dropped"
        );
        assert!(draws.is_latest(picked));
    }

    #[test]
    fn a_profile_switch_draws_its_icon_once_after_the_slide() {
        assert_eq!(dock(&[(0, Slide(SLIDE)), (0, Follow("b"))]), [(300, "b")]);
    }

    #[test]
    fn a_profile_only_passed_on_the_way_never_draws_its_icon() {
        let through = [
            (0, Slide(SLIDE)),
            (0, Follow("b")),
            (120, Slide(SLIDE)),
            (120, Follow("c")),
        ];
        assert_eq!(dock(&through), [(420, "c")]);
    }

    #[test]
    fn an_icon_picked_in_settings_shows_at_once_and_stays() {
        let picked = [(0, Slide(SLIDE)), (0, Follow("b")), (50, Pick("plum"))];
        assert_eq!(dock(&picked), [(50, "plum")]);
    }

    #[test]
    fn an_icon_that_still_waits_is_not_drawn_before_a_quit() {
        let quit = [(0, Slide(SLIDE)), (0, Follow("b")), (50, Quit)];
        assert_eq!(dock(&quit), []);
    }

    #[test]
    fn a_change_without_a_slide_draws_at_once() {
        assert_eq!(dock(&[(0, Follow("b"))]), [(0, "b")]);
    }

    #[test]
    fn hiding_the_window_ends_the_wait() {
        let hidden = [(0, Slide(5_000)), (0, Follow("b")), (50, Hide)];
        assert_eq!(dock(&hidden), [(100, "b")]);
    }

    #[test]
    fn a_slide_that_never_ends_holds_the_icon_no_longer_than_the_limit() {
        let stuck = [(0, Slide(u64::MAX)), (0, Follow("b"))];
        assert_eq!(dock(&stuck), [(1_000, "b")]);
    }

    #[test]
    fn a_theme_change_during_the_wait_replaces_the_icon_that_waited() {
        let changed = [(0, Slide(SLIDE)), (0, Follow("b")), (90, Follow("b dark"))];
        assert_eq!(dock(&changed), [(290, "b dark")]);
    }

    #[test]
    fn every_order_of_events_ends_on_the_newest_icon_and_never_draws_mid_slide() {
        const ICONS: [&str; 5] = ["0", "1", "2", "3", "4"];
        for mut code in 0..5usize.pow(5) {
            let (mut events, mut sliding_until, mut newest) = (Vec::new(), 0, None);
            let mut picks = Vec::new();
            let mut slides = Vec::new();
            for (step, icon) in ICONS.into_iter().enumerate() {
                let at = step as u64 * 70;
                match code % 5 {
                    0 => {
                        events.extend([(at, Slide(SLIDE)), (at, Follow(icon))]);
                        sliding_until = at + SLIDE;
                        slides.push(at..sliding_until);
                        newest = Some(icon);
                    }
                    1 => {
                        events.push((at, Follow(icon)));
                        newest = Some(icon);
                    }
                    2 => {
                        events.push((at, Pick(icon)));
                        picks.push((at, icon));
                        newest = Some(icon);
                    }
                    3 => {
                        events.push((at, Hide));
                        for slide in &mut slides {
                            slide.end = slide.end.min(at);
                        }
                    }
                    _ => {}
                }
                code /= 5;
            }
            let drawn = dock(&events);
            assert_eq!(drawn.last().map(|(_, icon)| *icon), newest, "{drawn:?}");
            for draw in &drawn {
                assert!(
                    picks.contains(draw) || !slides.iter().any(|slide| slide.contains(&draw.0)),
                    "{draw:?} was drawn during a slide: {drawn:?}"
                );
            }
            assert!(
                drawn
                    .last()
                    .is_none_or(|(at, _)| *at <= sliding_until.max(280) + LOOK_AGAIN)
            );
        }
    }
}
