use std::cell::{Cell, RefCell};

use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{class, msg_send};
use objc2_app_kit::{NSEventModifierFlags, NSEventType};

const LANG1_KEY_CODE: u16 = 0x68;
const LANG2_KEY_CODE: u16 = 0x66;

thread_local! {
    static HANDING_OVER: Cell<bool> = const { Cell::new(false) };
    static HANDED_OVER: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
}

fn switches_input_source(key_code: u16, modifiers: NSEventModifierFlags) -> bool {
    matches!(key_code, LANG1_KEY_CODE | LANG2_KEY_CODE)
        && !modifiers.contains(NSEventModifierFlags::Command)
}

unsafe fn hand_to_appkit(key_down: *mut AnyObject) {
    HANDING_OVER.set(true);
    unsafe {
        let application: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if let Some(application) = application.as_ref() {
            let _: () = msg_send![super(application, class!(NSApplication)), sendEvent: key_down];
        }
    }
    HANDING_OVER.set(false);
}

pub(crate) unsafe fn answer(
    key_event: *mut AnyObject,
    key_equivalent: bool,
    interrupt: impl FnOnce(),
) -> Option<bool> {
    unsafe {
        let event_type: NSEventType = msg_send![key_event, type];
        if !matches!(event_type, NSEventType::KeyDown | NSEventType::KeyUp) {
            return None;
        }
        let key_code: u16 = msg_send![key_event, keyCode];
        if event_type == NSEventType::KeyUp {
            return HANDED_OVER
                .with_borrow_mut(|keys| {
                    let before = keys.len();
                    keys.retain(|key| *key != key_code);
                    keys.len() != before
                })
                .then_some(true);
        }
        if !switches_input_source(key_code, msg_send![key_event, modifierFlags]) {
            HANDED_OVER.with_borrow_mut(|keys| keys.retain(|key| *key != key_code));
            return None;
        }
        if key_equivalent {
            return Some(false);
        }
        if !HANDING_OVER.get() {
            HANDED_OVER.with_borrow_mut(|keys| {
                if !keys.contains(&key_code) {
                    keys.push(key_code);
                }
            });
            interrupt();
            hand_to_appkit(key_event);
        }
        Some(true)
    }
}

pub(crate) unsafe fn taken_from_native_text(
    window: &AnyObject,
    event: *mut AnyObject,
    interrupt: impl FnOnce(),
) -> bool {
    unsafe {
        let event_type: NSEventType = msg_send![event, type];
        if event_type != NSEventType::KeyDown {
            return false;
        }
        let responder: *mut AnyObject = msg_send![window, firstResponder];
        let is_a = |class: &AnyClass| -> bool {
            let is: Bool = msg_send![responder, isKindOfClass: class];
            is.as_bool()
        };
        (is_a(class!(NSTextView)) || AnyClass::get(c"WKWebView").is_some_and(is_a))
            && answer(event, false, interrupt) == Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::{LANG1_KEY_CODE, LANG2_KEY_CODE, switches_input_source};
    use objc2_app_kit::NSEventModifierFlags;

    #[test]
    fn only_the_lang1_and_lang2_keys_switch_and_only_without_command() {
        let command = NSEventModifierFlags::Command;
        let others = [
            NSEventModifierFlags::Shift,
            NSEventModifierFlags::Option,
            NSEventModifierFlags::Control,
            NSEventModifierFlags::Function,
            NSEventModifierFlags::CapsLock,
        ];
        for key_code in 0..=u16::from(u8::MAX) {
            let language_key = matches!(key_code, LANG1_KEY_CODE | LANG2_KEY_CODE);
            for held in 0..1 << others.len() {
                let modifiers = others
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| held & (1 << index) != 0)
                    .fold(NSEventModifierFlags::empty(), |held, (_, flag)| {
                        held | *flag
                    });
                assert_eq!(switches_input_source(key_code, modifiers), language_key);
                assert!(!switches_input_source(key_code, modifiers | command));
            }
        }
    }
}
