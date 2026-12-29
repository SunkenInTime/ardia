use gpui::Keystroke;

const NAVIGATION_KEYS: [&str; 8] = [
    "up", "down", "left", "right", "pageup", "pagedown", "home", "end",
];

pub(crate) fn navigation_key_skips_ime(keystroke: &Keystroke) -> bool {
    keystroke.key_char.is_none()
        && !keystroke.modifiers.control
        && !keystroke.modifiers.function
        && !keystroke.modifiers.platform
        && NAVIGATION_KEYS.contains(&keystroke.key.as_str())
}

pub(crate) fn printable(keystroke: &Keystroke) -> bool {
    let modifiers = keystroke.modifiers;
    !modifiers.control
        && !modifiers.function
        && !modifiers.platform
        && keystroke
            .key_char
            .as_ref()
            .is_some_and(|text| text.chars().all(|c| !c.is_control()))
}

pub(crate) fn ime_sees_key_first(
    keystroke: &Keystroke,
    composing: bool,
    focused_editor: impl FnOnce() -> bool,
    interrupt: impl FnOnce(),
    prefers_ime: impl FnOnce() -> bool,
) -> bool {
    if keystroke.modifiers.alt {
        if !composing && !focused_editor() {
            return false;
        }
        interrupt();
    }
    composing || prefers_ime()
}

#[cfg(test)]
mod tests {
    use super::{NAVIGATION_KEYS, ime_sees_key_first, navigation_key_skips_ime, printable};
    use gpui::{Keystroke, Modifiers};

    fn key(modifiers: Modifiers, key: &str, key_char: &str) -> Keystroke {
        Keystroke {
            modifiers,
            key: key.into(),
            key_char: Some(key_char.into()),
            shift_consumed: false,
        }
    }

    fn nav(modifiers: Modifiers, key: &str) -> Keystroke {
        Keystroke {
            modifiers,
            key: key.into(),
            key_char: None,
            shift_consumed: false,
        }
    }

    #[test]
    fn navigation_keys_skip_the_ime() {
        for key in NAVIGATION_KEYS {
            for modifiers in [Modifiers::none(), Modifiers::shift(), Modifiers::alt()] {
                assert!(navigation_key_skips_ime(&nav(modifiers, key)), "{key}");
            }
        }
    }

    #[test]
    fn escape_letters_and_shortcuts_do_not_count_as_navigation() {
        for other in ["escape", "tab", "f1", "backspace"] {
            assert!(!navigation_key_skips_ime(&nav(Modifiers::none(), other)));
        }
        assert!(!navigation_key_skips_ime(&key(Modifiers::none(), "a", "a")));
        for modifiers in [
            Modifiers::control(),
            Modifiers::command(),
            Modifiers::function(),
        ] {
            assert!(!navigation_key_skips_ime(&nav(modifiers, "down")));
        }
    }

    fn offered(key: &Keystroke, focused: bool) -> bool {
        ime_sees_key_first(key, false, || focused, || {}, || true)
    }

    #[test]
    fn option_input_interrupts_a_pending_chord_before_checking_ime_preference() {
        let stroke = key(Modifiers::alt(), "l", "@");
        for (focused, composing, expected) in [
            (false, false, false),
            (true, false, true),
            (false, true, true),
        ] {
            let pending = std::cell::Cell::new(true);
            let routed = ime_sees_key_first(
                &stroke,
                composing,
                || focused,
                || pending.set(false),
                || !pending.get(),
            );
            assert_eq!(routed, expected);
            assert_eq!(pending.get(), !expected);
        }
    }

    #[test]
    fn option_shortcuts_skip_the_ime_outside_editors() {
        assert!(offered(&key(Modifiers::none(), "a", "a"), false));
        assert!(offered(&key(Modifiers::shift(), "a", "A"), false));
        assert!(!offered(&key(Modifiers::alt(), "g", "©"), false));
        assert!(!offered(
            &key(Modifiers::shift() | Modifiers::alt(), "o", "Ø"),
            false
        ));
    }

    #[test]
    fn a_focused_editor_gets_option_characters_and_dead_keys_first() {
        let alt = Modifiers::alt();
        for (base, text) in [("l", "@"), ("e", "€"), ("n", "")] {
            let stroke = key(alt, base, text);
            assert!(printable(&stroke));
            assert!(offered(&stroke, true));
        }
        let shifted = key(alt | Modifiers::shift(), "o", "Ø");
        assert!(printable(&shifted));
        assert!(offered(&shifted, true));
        for other in [
            Modifiers::command(),
            Modifiers::control(),
            Modifiers::function(),
        ] {
            assert!(!printable(&key(alt | other, "l", "@")));
        }
        assert!(!printable(&key(alt, "tab", "\t")));
        let mut delete = key(alt, "backspace", "");
        delete.key_char = None;
        assert!(!printable(&delete));
    }
}
