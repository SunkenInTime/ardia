use std::cell::Cell;

thread_local! {
    static MUST_NOT_WAIT: Cell<bool> = const { Cell::new(false) };
}

struct Restore(bool);

impl Drop for Restore {
    fn drop(&mut self) {
        MUST_NOT_WAIT.set(self.0);
    }
}

pub fn without_waiting<R>(work: impl FnOnce() -> R) -> R {
    let _restore = Restore(MUST_NOT_WAIT.replace(true));
    work()
}

pub(crate) fn waiting_for(what: &str) {
    assert!(
        !MUST_NOT_WAIT.get(),
        "waited for {what} on a thread that must not wait"
    );
}
