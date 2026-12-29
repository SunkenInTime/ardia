use std::cell::Cell;

use crate::Modifiers;

#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeKey {
    pub code: u32,
    pub modifiers: Modifiers,
    pub layout: u8,
    pub repeat: bool,
}

thread_local! {
    static PRESSED: Cell<Option<NativeKey>> = const { Cell::new(None) };
}

struct Restore(Option<NativeKey>);

impl Drop for Restore {
    fn drop(&mut self) {
        PRESSED.set(self.0);
    }
}

#[allow(missing_docs)]
pub fn with_native_key<R>(key: NativeKey, handle: impl FnOnce() -> R) -> R {
    let _restore = Restore(PRESSED.replace(Some(key)));
    handle()
}

#[allow(missing_docs)]
pub fn native_key() -> Option<NativeKey> {
    PRESSED.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_known_only_while_its_own_press_is_handled() {
        let key = |code| NativeKey {
            code,
            modifiers: Modifiers::control_shift(),
            layout: 0,
            repeat: false,
        };
        assert_eq!(native_key(), None);
        with_native_key(key(1), || {
            assert_eq!(native_key(), Some(key(1)));
            with_native_key(key(2), || assert_eq!(native_key(), Some(key(2))));
            assert_eq!(native_key(), Some(key(1)));
        });
        assert_eq!(native_key(), None);
        let failed = std::panic::catch_unwind(|| with_native_key(key(3), || panic!("handler")));
        assert!(failed.is_err() && native_key().is_none());
    }
}
