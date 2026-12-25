use gpui::{KeyDownEvent, Keystroke, Modifiers, NativeKey, TestAppContext, with_native_key};

use super::support::Browser;
use crate::mock::HostCall;

const NINE: u32 = 0x39;

fn asked(browser: &Browser) -> Vec<(u32, bool)> {
    let calls = browser.host.take_calls();
    calls
        .into_iter()
        .filter_map(|call| match call {
            HostCall::ExtensionShortcut(_, key, held) => Some((key.code, held)),
            _ => None,
        })
        .collect()
}

fn press(browser: &Browser, cx: &mut TestAppContext, keys: &str, code: u32, modifiers: Modifiers) {
    let key = NativeKey {
        code,
        modifiers,
        layout: 0,
    };
    with_native_key(key, || cx.simulate_keystrokes(browser.handle.into(), keys));
}

#[gpui::test]
fn a_key_the_open_address_bar_has_no_use_for_is_offered_to_extensions(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.keys(cx, "cmd-l");
    asked(&browser);
    press(&browser, cx, "ctrl-(", NINE, Modifiers::control_shift());
    assert_eq!(asked(&browser), [(NINE, false)]);
    let alt_shift = Modifiers {
        alt: true,
        ..Modifiers::shift()
    };
    press(&browser, cx, "alt-shift-m", 0x4D, alt_shift);
    assert_eq!(asked(&browser), [(0x4D, false)]);
}

#[gpui::test]
fn typing_and_the_address_bars_own_keys_are_never_offered(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.keys(cx, "cmd-l");
    asked(&browser);
    for (keys, code) in [("a", 0x41), ("left", 0x25), ("backspace", 0x08)] {
        press(&browser, cx, keys, code, Modifiers::none());
    }
    press(&browser, cx, "shift-a", 0x41, Modifiers::shift());
    let word = if cfg!(target_os = "macos") {
        "alt-left"
    } else {
        "ctrl-left"
    };
    press(&browser, cx, word, 0x25, Modifiers::control());
    browser.keys(cx, "ctrl-shift-9");
    assert_eq!(asked(&browser), []);
}

#[gpui::test]
fn a_key_that_types_with_altgr_is_never_offered(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.keys(cx, "cmd-l");
    asked(&browser);
    let modifiers = Modifiers {
        control: true,
        alt: true,
        ..Modifiers::none()
    };
    let key = NativeKey {
        code: 0x51,
        modifiers,
        layout: 0,
    };
    let mut keystroke = Keystroke::parse("ctrl-alt-q").unwrap();
    keystroke.key_char = Some("@".into());
    let event = KeyDownEvent {
        keystroke,
        is_held: false,
        prefer_character_input: true,
    };
    with_native_key(key, || {
        gpui::VisualTestContext::from_window(browser.handle.into(), cx).simulate_event(event)
    });
    assert_eq!(asked(&browser), []);
}
