use crate::{MacDisplay, main_thread_marker};
use core_graphics::display::CGDirectDisplayID;
use dispatch2::{DispatchQoS, DispatchQueue, DispatchTime, GlobalQueueIdentifier, MainThreadBound};
use objc2::{
    Message,
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
    sel,
};
use objc2_app_kit::NSScreen;
use objc2_foundation::{NSObjectProtocol, NSProcessInfo};
use std::{cell::RefCell, sync::LazyLock, time::Duration};

const MACOS_VERSIONS_WITH_SCREENS_OFF_MAIN_TESTED: [isize; 3] = [15, 26, 27];
const ASK_DIRECTLY_SWITCH: &str = "--ardia-ask-screens-directly";
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
const MOST_UNPLUGGED_SCREENS_KEPT: usize = 16;

static MAY_ASK_OFF_MAIN: LazyLock<bool> = LazyLock::new(|| {
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    MACOS_VERSIONS_WITH_SCREENS_OFF_MAIN_TESTED.contains(&version.majorVersion)
        && !std::env::args_os().any(|argument| argument == ASK_DIRECTLY_SWITCH)
});

thread_local! {
    static RATES: RefCell<ScreenRates> = RefCell::default();
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ScreenRate {
    pub shortest_interval: f64,
    pub highest_hertz: f64,
}

impl ScreenRate {
    fn is_plausible(self) -> bool {
        self.shortest_interval > 0.0 && self.highest_hertz > 0.0
    }
}

struct Question {
    id: CGDirectDisplayID,
    screen: Retained<NSScreen>,
}

unsafe impl Send for Question {}

#[derive(Default)]
struct ScreenRates {
    known: Vec<(CGDirectDisplayID, ScreenRate)>,
    asking: bool,
    ask_again: bool,
    overdue: bool,
    wait: u64,
    waiting: bool,
}

#[derive(Debug, PartialEq)]
enum Outcome {
    AskAgain,
    Changed,
    Unchanged,
}

impl ScreenRates {
    fn known(&self, id: CGDirectDisplayID) -> Option<ScreenRate> {
        self.last_answer(id)
            .filter(|rate| !self.overdue && rate.is_plausible())
    }

    fn last_answer(&self, id: CGDirectDisplayID) -> Option<ScreenRate> {
        self.known
            .iter()
            .find(|(known, _)| *known == id)
            .map(|(_, rate)| *rate)
    }

    fn learn(&mut self, id: CGDirectDisplayID, rate: ScreenRate) {
        self.known.retain(|(known, _)| *known != id);
        self.known.push((id, rate));
    }

    fn drop_oldest_unplugged(&mut self, connected: &[CGDirectDisplayID]) {
        let unplugged = |id: &CGDirectDisplayID| !connected.contains(id);
        let mut spare = self
            .known
            .iter()
            .filter(|(id, _)| unplugged(id))
            .count()
            .saturating_sub(MOST_UNPLUGGED_SCREENS_KEPT);
        self.known.retain(|(id, _)| {
            let dropped = spare > 0 && unplugged(id);
            spare -= usize::from(dropped);
            !dropped
        });
    }

    fn begin(&mut self) -> bool {
        self.ask_again = self.asking;
        !std::mem::replace(&mut self.asking, true)
    }

    fn start_wait(&mut self) -> Option<u64> {
        if std::mem::replace(&mut self.waiting, true) {
            return None;
        }
        self.wait += 1;
        Some(self.wait)
    }

    fn give_up(&mut self, wait: u64) -> bool {
        let overdue = self.waiting && self.wait == wait;
        self.overdue |= overdue;
        overdue
    }

    fn finish(&mut self, answers: &[(CGDirectDisplayID, ScreenRate)]) -> Outcome {
        self.asking = false;
        if std::mem::take(&mut self.ask_again) {
            return Outcome::AskAgain;
        }
        self.overdue = false;
        self.waiting = false;
        let mut outcome = Outcome::Unchanged;
        for (id, rate) in answers {
            if self.last_answer(*id).is_some_and(|last| last != *rate) {
                self.learn(*id, *rate);
                outcome = Outcome::Changed;
            }
        }
        outcome
    }
}

pub(crate) fn rate_of(id: CGDirectDisplayID) -> ScreenRate {
    if let Some(rate) = RATES.with_borrow(|rates| rates.known(id)) {
        return rate;
    }
    let rate = MacDisplay(id)
        .get_nsscreen()
        .map_or_else(ScreenRate::default, |screen| ask(&screen));
    if *MAY_ASK_OFF_MAIN {
        RATES.with_borrow_mut(|rates| rates.learn(id, rate));
    }
    rate
}

pub(crate) fn ask_again(delegate: &AnyObject) {
    if !*MAY_ASK_OFF_MAIN || !RATES.with_borrow_mut(ScreenRates::begin) {
        return;
    }
    let main_thread = main_thread_marker().expect("displays require the main thread");
    let questions = NSScreen::screens(main_thread)
        .into_iter()
        .filter_map(|screen| {
            let id = crate::window::display_id_for_screen(
                Retained::as_ptr(&screen).cast_mut().cast::<AnyObject>(),
            )?;
            Some(Question { id, screen })
        })
        .collect::<Vec<_>>();
    let connected = questions
        .iter()
        .map(|question| question.id)
        .collect::<Vec<_>>();
    let started_wait = RATES.with_borrow_mut(|rates| {
        rates.drop_oldest_unplugged(&connected);
        rates.start_wait()
    });
    if let Some(wait) = started_wait {
        give_up_after_timeout(delegate, wait);
    }
    let delegate = MainThreadBound::new(delegate.retain(), main_thread);
    DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
        DispatchQoS::UserInitiated,
    ))
    .exec_async(move || {
        let answers = autoreleasepool(|_| {
            questions
                .iter()
                .map(|question| (question.id, ask(&question.screen)))
                .collect::<Vec<_>>()
        });
        DispatchQueue::main().exec_async(move || {
            drop(questions);
            let main_thread = main_thread_marker().expect("the main queue runs on the main thread");
            let delegate = delegate.into_inner(main_thread);
            match RATES.with_borrow_mut(|rates| rates.finish(&answers)) {
                Outcome::AskAgain => ask_again(&delegate),
                Outcome::Changed => crate::platform::report_rates_changed(&delegate),
                Outcome::Unchanged => {}
            }
        });
    });
}

fn give_up_after_timeout(delegate: &AnyObject, wait: u64) {
    let main_thread = main_thread_marker().expect("displays require the main thread");
    let delegate = MainThreadBound::new(delegate.retain(), main_thread);
    let timeout = DispatchTime::try_from(ANSWER_TIMEOUT).expect("ten seconds fit in a time");
    let scheduled = DispatchQueue::main().after(timeout, move || {
        let main_thread = main_thread_marker().expect("the main queue runs on the main thread");
        let delegate = delegate.into_inner(main_thread);
        if RATES.with_borrow_mut(|rates| rates.give_up(wait)) {
            crate::platform::report_rates_changed(&delegate);
        }
    });
    if scheduled.is_err() {
        log::error!("failed to limit the wait for the screens' refresh rates");
    }
}

fn ask(screen: &NSScreen) -> ScreenRate {
    ScreenRate {
        shortest_interval: screen.minimumRefreshInterval(),
        highest_hertz: if screen.respondsToSelector(sel!(maximumFramesPerSecond)) {
            screen.maximumFramesPerSecond() as f64
        } else {
            0.0
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{MOST_UNPLUGGED_SCREENS_KEPT, Outcome, ScreenRate, ScreenRates};

    const SCREEN: u32 = 7;
    const STEPS: u32 = 7;
    const KINDS: u32 = 5;

    fn rate(hertz: u32) -> ScreenRate {
        ScreenRate {
            shortest_interval: 1.0 / f64::from(hertz),
            highest_hertz: f64::from(hertz),
        }
    }

    #[derive(Default)]
    struct Mac {
        rates: ScreenRates,
        hertz: u32,
        shown: u32,
        asked: Option<u32>,
        wait: Option<u64>,
        overdue: bool,
    }

    impl Mac {
        fn new() -> Self {
            let mut mac = Self {
                hertz: 60,
                ..Self::default()
            };
            mac.read();
            mac
        }

        fn read(&mut self) {
            let known = self.rates.known(SCREEN);
            let now = rate(self.hertz);
            if known.is_none() {
                self.rates.learn(SCREEN, now);
            }
            self.shown = known.unwrap_or(now).highest_hertz as u32;
        }

        fn ask(&mut self) {
            if self.rates.begin() {
                assert!(self.asked.replace(self.hertz).is_none(), "one question");
                self.wait = self.rates.start_wait().or(self.wait);
            }
        }

        fn notice(&mut self) {
            self.read();
            self.ask();
        }

        fn answer(&mut self, sensible: bool) {
            let Some(asked) = self.asked.take() else {
                return;
            };
            let right = self.shown == self.hertz;
            let answer = if sensible {
                rate(asked)
            } else {
                ScreenRate::default()
            };
            match self.rates.finish(&[(SCREEN, answer)]) {
                Outcome::AskAgain => self.ask(),
                Outcome::Changed => {
                    self.overdue = false;
                    self.read();
                }
                Outcome::Unchanged => self.overdue = false,
            }
            assert!(!right || self.shown == self.hertz, "an answer spoiled it");
        }

        fn wait_too_long(&mut self) {
            if self.wait.is_some_and(|wait| self.rates.give_up(wait)) {
                self.overdue = true;
                self.read();
            }
        }
    }

    #[test]
    fn every_order_of_changes_and_answers_ends_on_the_newest_rate() {
        for order in 0..KINDS.pow(STEPS) {
            let mut mac = Mac::new();
            for step in 0..STEPS {
                match order / KINDS.pow(step) % KINDS {
                    0 => {
                        mac.hertz += 1;
                        mac.notice();
                    }
                    1 => mac.notice(),
                    2 => mac.answer(true),
                    3 => mac.answer(false),
                    _ => mac.wait_too_long(),
                }
                assert!(!mac.overdue || mac.shown == mac.hertz, "order {order}");
            }
            for _ in 0..2 {
                mac.answer(true);
            }
            assert!(mac.asked.is_none(), "order {order} never stops asking");
            assert_eq!(mac.shown, mac.hertz, "order {order}");
            mac.read();
            assert_eq!(mac.rates.known(SCREEN), Some(rate(mac.hertz)));
        }
    }

    #[test]
    fn the_first_usable_rate_of_a_screen_that_gave_none_is_reported() {
        let mut rates = ScreenRates::default();
        rates.learn(SCREEN, ScreenRate::default());
        assert_eq!(rates.known(SCREEN), None);
        rates.begin();
        assert_eq!(
            rates.finish(&[(SCREEN, ScreenRate::default())]),
            Outcome::Unchanged
        );
        rates.begin();
        assert_eq!(rates.finish(&[(SCREEN, rate(60))]), Outcome::Changed);
        assert_eq!(rates.known(SCREEN), Some(rate(60)));
        rates.begin();
        assert_eq!(rates.finish(&[(SCREEN + 1, rate(60))]), Outcome::Unchanged);
    }

    #[test]
    fn repeating_a_question_never_restarts_the_wait() {
        let mut mac = Mac::new();
        mac.notice();
        let first = mac.wait;
        for _ in 0..3 {
            mac.hertz += 1;
            mac.notice();
            mac.answer(true);
        }
        assert_eq!(mac.wait, first);
        mac.wait_too_long();
        assert_eq!(mac.shown, mac.hertz);
        mac.answer(true);
        mac.notice();
        assert_ne!(mac.wait, first);
        assert!(!mac.rates.give_up(first.unwrap()));
    }

    #[test]
    fn only_unplugged_screens_are_forgotten() {
        let mut rates = ScreenRates::default();
        rates.learn(SCREEN, rate(120));
        for visitor in 100..140 {
            rates.learn(visitor, rate(60));
            rates.drop_oldest_unplugged(&[SCREEN, visitor]);
        }
        rates.drop_oldest_unplugged(&[SCREEN]);
        assert_eq!(rates.known(SCREEN), Some(rate(120)));
        assert_eq!(rates.known.len(), 1 + MOST_UNPLUGGED_SCREENS_KEPT);
        assert!(rates.known(139).is_some() && rates.known(100).is_none());
    }
}
