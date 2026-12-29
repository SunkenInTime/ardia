use std::cell::Cell;
use std::marker::PhantomData;

use crate::Millis;

thread_local! {
    static NEXT: Cell<Option<Millis>> = const { Cell::new(None) };
}

pub struct SteppedClock(PhantomData<*const ()>);

impl SteppedClock {
    pub fn from(at: Millis) -> SteppedClock {
        NEXT.with(|next| next.set(Some(at)));
        SteppedClock(PhantomData)
    }
}

impl Drop for SteppedClock {
    fn drop(&mut self) {
        NEXT.with(|next| next.set(None));
    }
}

pub(crate) fn step() -> Option<Millis> {
    NEXT.with(|next| {
        let at = next.get()?;
        next.set(Some(at + 1));
        Some(at)
    })
}

#[test]
fn a_stepped_clock_moves_one_millisecond_per_look_and_only_on_its_own_thread() {
    let at = 1_795_000_000_000;
    let clock = SteppedClock::from(at);
    assert_eq!([crate::now_ms(), crate::now_ms()], [at, at + 1]);
    let elsewhere = std::thread::spawn(crate::now_ms).join().unwrap();
    assert!(elsewhere != at + 2 && crate::now_ms() == at + 2);
    drop(clock);
    assert!(crate::now_ms() > at + 3);
}
