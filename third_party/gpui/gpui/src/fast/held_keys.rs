use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    time::{Duration, Instant},
};

use crate::{App, DispatchEventResult, PlatformInput, Window, WindowId};

const MOST_KEYS: usize = 16;
const LATEST_QUEUED_REPEAT: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Default)]
enum Repeating {
    #[default]
    No,
    Yes,
    LetGo(Instant),
}

impl Repeating {
    fn noted(repeats: bool) -> Self {
        if repeats {
            Repeating::Yes
        } else {
            Repeating::No
        }
    }

    fn let_go(self, now: Instant) -> Self {
        match self {
            Repeating::Yes => Repeating::LetGo(now),
            unchanged => unchanged,
        }
    }

    fn at(self, now: Instant) -> bool {
        match self {
            Repeating::No => false,
            Repeating::Yes => true,
            Repeating::LetGo(at) => now.saturating_duration_since(at) < LATEST_QUEUED_REPEAT,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(hidden)]
pub enum NativeRepeat {
    #[default]
    No,
    Yes,
    SeemsTo,
    QueuedBeforeAClosing,
}

impl From<bool> for NativeRepeat {
    fn from(is_a_repeat: bool) -> Self {
        if is_a_repeat {
            NativeRepeat::Yes
        } else {
            NativeRepeat::No
        }
    }
}

#[derive(Default)]
struct NativePress {
    repeat: NativeRepeat,
    any_shift_names: Vec<String>,
}

thread_local! {
    static NATIVE_PRESS: RefCell<Option<NativePress>> = const { RefCell::new(None) };
    static KEY_REPEATS: Cell<Repeating> = const { Cell::new(Repeating::No) };
    static CLOSINGS: RefCell<Closings> = const { RefCell::new(Closings::NONE) };
    static LET_GO: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

#[doc(hidden)]
pub fn note_key_repeats(repeats: bool) {
    KEY_REPEATS.set(Repeating::noted(repeats));
}

#[doc(hidden)]
pub fn note_key_let_go() {
    KEY_REPEATS.set(KEY_REPEATS.get().let_go(Instant::now()));
}

#[doc(hidden)]
pub fn key_repeats() -> bool {
    KEY_REPEATS.get().at(Instant::now())
}

#[doc(hidden)]
pub fn dispatch_native_key<R>(
    repeat: impl Into<NativeRepeat>,
    any_shift_names: Vec<String>,
    dispatch: impl FnOnce() -> R,
) -> R {
    struct Ended;
    impl Drop for Ended {
        fn drop(&mut self) {
            NATIVE_PRESS.take();
        }
    }
    let _ended = Ended;
    NATIVE_PRESS.set(Some(NativePress {
        repeat: repeat.into(),
        any_shift_names,
    }));
    dispatch()
}

struct Closings {
    watched: bool,
    count: u64,
    held: Vec<(String, u64)>,
}

impl Closings {
    const NONE: Self = Closings {
        watched: false,
        count: 0,
        held: Vec::new(),
    };

    fn first_seen_by(&self, name: &String) -> Option<u64> {
        let held = self.held.iter().find(|(held, _)| held == name);
        held.map(|(_, closing)| *closing)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(hidden)]
pub struct KeyHold {
    watched: bool,
    first_closing: Option<u64>,
    next_closing: u64,
}

impl KeyHold {
    #[doc(hidden)]
    pub fn survived_a_closing(&self) -> bool {
        self.first_closing.is_some()
    }

    fn closing_that_ends_it(&self) -> u64 {
        self.first_closing.unwrap_or(self.next_closing)
    }

    fn known_only_by_its_window(self) -> Self {
        KeyHold {
            watched: false,
            first_closing: None,
            ..self
        }
    }

    fn continues(&self, closing: u64) -> bool {
        match self.first_closing {
            Some(first) => first == closing,
            None => !self.watched || closing >= self.next_closing,
        }
    }
}

#[doc(hidden)]
pub fn watch_key_holds() {
    CLOSINGS.with_borrow_mut(|closings| closings.watched = true);
}

#[doc(hidden)]
pub fn note_window_closed(held: Vec<String>) {
    CLOSINGS.with_borrow_mut(|closings| {
        closings.held = held
            .into_iter()
            .map(|name| {
                let closing = closings.first_seen_by(&name).unwrap_or(closings.count);
                (name, closing)
            })
            .collect();
        closings.count += 1;
    });
}

#[doc(hidden)]
pub fn note_keys_still_held(names: &[String]) {
    CLOSINGS.with_borrow_mut(|closings| closings.held.retain(|(name, _)| names.contains(name)));
}

#[doc(hidden)]
pub fn note_key_is_up(name: String) {
    LET_GO.with_borrow_mut(|names| {
        if !names.contains(&name) {
            names.push(name);
        }
    });
}

#[doc(hidden)]
pub fn key_hold(names: &[String]) -> KeyHold {
    CLOSINGS.with_borrow(|closings| KeyHold {
        watched: closings.watched,
        first_closing: names.iter().find_map(|name| closings.first_seen_by(name)),
        next_closing: closings.count,
    })
}

#[derive(Clone, Copy)]
enum Press {
    New,
    Repeat,
    InPage { marked_repeat: bool },
}

struct HeldKey {
    names: Vec<String>,
    pressed_in: WindowId,
    closing_that_ends_it: u64,
}

#[derive(Default)]
pub(crate) struct HeldKeys(VecDeque<HeldKey>);

impl HeldKeys {
    fn outlived_its_window(
        &mut self,
        window: WindowId,
        names: &[String],
        press: Press,
        hold: KeyHold,
        is_open: impl Fn(WindowId) -> bool,
    ) -> bool {
        for name in LET_GO.take() {
            self.0.retain(|key| !key.names.contains(&name));
        }
        let is_this = |key: &HeldKey| names.iter().any(|name| key.names.contains(name));
        let known = self.0.iter().find(|key| is_this(key));
        let closed = known.is_some_and(|key| !is_open(key.pressed_in));
        let continues = known.is_some_and(|key| hold.continues(key.closing_that_ends_it));
        let held = match press {
            Press::New => false,
            Press::Repeat => continues,
            Press::InPage { .. } if closed => hold.survived_a_closing() && continues,
            Press::InPage { marked_repeat } => marked_repeat && continues,
        };
        if held {
            return closed;
        }
        self.0.retain(|key| !is_this(key));
        if self.0.len() == MOST_KEYS {
            self.0.pop_front();
        }
        self.0.push_back(HeldKey {
            names: names.to_vec(),
            pressed_in: window,
            closing_that_ends_it: hold.closing_that_ends_it(),
        });
        false
    }

    fn let_go(&mut self, name: &String, is_open: impl Fn(WindowId) -> bool) {
        let may_be_half_a_repeat = CLOSINGS.with_borrow(|closings| closings.watched);
        self.0.retain(|key| {
            !key.names.contains(name) || (may_be_half_a_repeat && !is_open(key.pressed_in))
        });
    }
}

pub(crate) fn drop_outlived(
    window: &Window,
    event: &PlatformInput,
    cx: &mut App,
) -> Option<DispatchEventResult> {
    if cfg!(target_os = "macos") {
        return None;
    }
    let press = match event {
        PlatformInput::KeyDown(press) => press,
        PlatformInput::KeyUp(release) => {
            note_key_let_go();
            let windows = &cx.windows;
            cx.held_keys.let_go(&release.keystroke.key, |origin| {
                windows.contains_key(origin)
            });
            return None;
        }
        PlatformInput::MouseDown(_) | PlatformInput::MouseUp(_) => {
            note_key_repeats(false);
            return None;
        }
        _ => return None,
    };
    let native = NATIVE_PRESS.take().unwrap_or_default();
    let mut names = native.any_shift_names;
    names.push(press.keystroke.key.clone());
    let repeats = press.is_held || native.repeat != NativeRepeat::No;
    note_key_repeats(repeats);
    let hold = match native.repeat {
        NativeRepeat::QueuedBeforeAClosing => key_hold(&names).known_only_by_its_window(),
        NativeRepeat::No | NativeRepeat::Yes | NativeRepeat::SeemsTo => key_hold(&names),
    };
    let certain = !matches!(native.repeat, NativeRepeat::No | NativeRepeat::SeemsTo);
    let kind = if press.is_held || certain {
        Press::Repeat
    } else {
        Press::New
    };
    let windows = &cx.windows;
    cx.held_keys
        .outlived_its_window(
            window.window_handle().window_id(),
            &names,
            kind,
            hold,
            |origin| windows.contains_key(origin),
        )
        .then_some(DispatchEventResult {
            propagate: false,
            default_prevented: true,
            invalidated: false,
        })
}

impl App {
    #[doc(hidden)]
    pub fn page_key_outlived_its_window(
        &mut self,
        window: WindowId,
        names: &[String],
        marked_repeat: bool,
        hold: KeyHold,
    ) -> bool {
        let windows = &self.windows;
        self.held_keys.outlived_its_window(
            window,
            names,
            Press::InPage { marked_repeat },
            hold,
            |origin| windows.contains_key(origin),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, LATEST_QUEUED_REPEAT, Repeating};

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Step {
        Press,
        Repeat,
        LetGo,
        Click,
        Wait,
    }

    const STEPS: [Step; 5] = [
        Step::Press,
        Step::Repeat,
        Step::LetGo,
        Step::Click,
        Step::Wait,
    ];
    const WAIT: Duration = Duration::from_millis(100);

    fn asked_by_a_repeat(steps: &[Step]) -> bool {
        let said = |step: &Step| matches!(step, Step::Press | Step::Repeat | Step::Click);
        let Some(last) = steps.iter().rposition(said) else {
            return false;
        };
        let waits = steps[last + 1..]
            .iter()
            .skip_while(|step| **step != Step::LetGo)
            .filter(|step| **step == Step::Wait)
            .count() as u32;
        steps[last] == Step::Repeat && WAIT * waits < LATEST_QUEUED_REPEAT
    }

    #[test]
    fn only_a_repeat_that_nothing_followed_counts_as_one_in_every_order_of_steps() {
        const LENGTH: u32 = 7;
        let start = Instant::now();
        for plan in 0..STEPS.len().pow(LENGTH) {
            let (mut state, mut now) = (Repeating::default(), start);
            let mut done = Vec::with_capacity(LENGTH as usize);
            for at in 0..LENGTH {
                let step = STEPS[plan / STEPS.len().pow(at) % STEPS.len()];
                done.push(step);
                match step {
                    Step::Press | Step::Click => state = Repeating::noted(false),
                    Step::Repeat => state = Repeating::noted(true),
                    Step::LetGo => state = state.let_go(now),
                    Step::Wait => now += WAIT,
                }
                assert_eq!(state.at(now), asked_by_a_repeat(&done), "{done:?}");
            }
        }
    }
}
