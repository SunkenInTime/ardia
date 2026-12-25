use std::cell::Cell;

use crate::Modifiers;

/// The key as the operating system reported it: a virtual key code on Windows, an XKB key code on Linux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeKey {
    /// The system's code for the key, which doesn't depend on what the key types.
    pub code: u32,
    /// Every modifier held, also a Shift that only changed the typed character.
    pub modifiers: Modifiers,
    /// Which of the keyboard layouts set up in X11 was active, 0 elsewhere.
    pub layout: u8,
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

/// Runs `handle` for the key press `key`, which [`native_key`] returns meanwhile.
pub fn with_native_key<R>(key: NativeKey, handle: impl FnOnce() -> R) -> R {
    let _restore = Restore(PRESSED.replace(Some(key)));
    handle()
}

/// The key press being handled right now, on Windows and Linux.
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
