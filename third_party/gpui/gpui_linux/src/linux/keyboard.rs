use collections::HashMap;
use gpui::{
    KeybindingKeystroke, Keystroke, Modifiers, PlatformKeyboardLayout, PlatformKeyboardMapper,
    SharedString,
};

#[derive(Clone)]
pub(crate) struct LinuxKeyboardLayout {
    name: SharedString,
    shifted: Vec<(char, char)>,
    letter_keys: LetterKeys,
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct LetterKeys {
    another_script: bool,
    symbols: Vec<(char, char, bool)>,
}

#[derive(Default)]
pub(crate) struct LinuxKeyboardMapper {
    letter_keys: LetterKeys,
}

impl PlatformKeyboardMapper for LinuxKeyboardMapper {
    fn map_key_equivalent(&self, keystroke: Keystroke, _: bool) -> KeybindingKeystroke {
        KeybindingKeystroke::from_keystroke(keystroke)
    }

    fn get_key_equivalents(&self) -> Option<&HashMap<char, char>> {
        None
    }

    fn latin_equivalents(&self, typed: &Keystroke) -> Vec<Keystroke> {
        let held = typed.modifiers;
        if !(held.control || held.alt || held.platform) {
            return Vec::new();
        }
        self.letter_keys
            .symbols
            .iter()
            .filter(|(symbol, ..)| typed.key.chars().eq([*symbol]))
            .map(|(_, letter, shift)| Keystroke {
                modifiers: Modifiers {
                    shift: held.shift || *shift,
                    ..held
                },
                key: letter.to_string(),
                ..typed.clone()
            })
            .collect()
    }
}

impl PlatformKeyboardLayout for LinuxKeyboardLayout {
    fn id(&self) -> &str {
        &self.name
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn shifted_symbols(&self) -> Vec<(char, char)> {
        self.shifted.clone()
    }

    fn types_latin_letters(&self) -> bool {
        !self.letter_keys.another_script
    }
}

impl LinuxKeyboardLayout {
    pub(crate) fn new(name: SharedString) -> Self {
        Self {
            name,
            shifted: Vec::new(),
            letter_keys: LetterKeys::default(),
        }
    }

    #[cfg(any(feature = "wayland", feature = "x11"))]
    pub(crate) fn mapper(&self) -> LinuxKeyboardMapper {
        LinuxKeyboardMapper {
            letter_keys: self.letter_keys.clone(),
        }
    }

    #[cfg(any(feature = "wayland", feature = "x11"))]
    pub(crate) fn from_keymap(
        keymap: &xkbcommon::xkb::Keymap,
        layout: xkbcommon::xkb::LayoutIndex,
    ) -> Self {
        Self {
            name: keymap.layout_get_name(layout).to_string().into(),
            shifted: shifted_symbols(keymap, layout),
            letter_keys: letter_keys(keymap, layout),
        }
    }
}

#[cfg(any(feature = "wayland", feature = "x11"))]
const US_KEYS: [(u32, &str, &str); 4] = [
    (24, "qwertyuiop[]", "QWERTYUIOP{}"),
    (38, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
    (51, "\\", "|"),
    (52, "zxcvbnm,./", "ZXCVBNM<>?"),
];

#[cfg(any(feature = "wayland", feature = "x11"))]
fn letter_keys(keymap: &xkbcommon::xkb::Keymap, layout: xkbcommon::xkb::LayoutIndex) -> LetterKeys {
    use xkbcommon::xkb;

    let typed = |raw: u32, shift: bool| {
        let level = xkb::LevelIndex::from(shift);
        let [sym] = keymap.key_get_syms_by_level(xkb::Keycode::new(raw), layout, level) else {
            return None;
        };
        let text = xkb::keysym_to_utf8(*sym);
        text.trim_end_matches('\0').chars().next()
    };
    let keys = US_KEYS
        .iter()
        .flat_map(|(first, plain, shifted)| (*first..).zip(plain.chars().zip(shifted.chars())));
    let mut found = LetterKeys::default();
    for (raw, (us, us_shifted)) in keys {
        if let Some(typed) = typed(raw, false) {
            if typed.is_ascii_alphabetic() {
                return LetterKeys::default();
            }
            found.another_script |= gpui::types_another_script(typed);
            if typed.is_ascii_punctuation() && typed != us {
                found.symbols.push((typed, us, false));
            }
        }
        match typed(raw, true) {
            Some(typed) if typed.is_ascii_punctuation() || matches!(typed, '÷' | '×') => {
                found.symbols.push((typed, us, true));
            }
            Some(typed) if gpui::types_another_script(typed) && !us.is_ascii_alphabetic() => {
                found.symbols.push((us_shifted, us, true));
            }
            _ => {}
        }
    }
    if found.another_script {
        found
    } else {
        LetterKeys::default()
    }
}

#[cfg(any(feature = "wayland", feature = "x11"))]
pub(crate) fn shifted_symbols(
    keymap: &xkbcommon::xkb::Keymap,
    layout: xkbcommon::xkb::LayoutIndex,
) -> Vec<(char, char)> {
    use xkbcommon::xkb;

    let single = |sym: xkb::Keysym| {
        let text = xkb::keysym_to_utf8(sym);
        let mut chars = text.trim_end_matches('\0').chars();
        let c = chars.next()?;
        chars.next().is_none().then_some(c)
    };
    let mut pairs = Vec::new();
    for raw in keymap.min_keycode().raw()..=keymap.max_keycode().raw() {
        let key = xkb::Keycode::new(raw);
        let level = |index: xkb::LevelIndex| match keymap.key_get_syms_by_level(key, layout, index)
        {
            [sym] => Some(*sym),
            _ => None,
        };
        let Some(base) = level(0) else {
            continue;
        };
        let shifted = level(1).unwrap_or(base);
        if base.is_keypad_key() || shifted.is_keypad_key() {
            continue;
        }
        if let (Some(base), Some(shifted)) = (single(base), single(shifted)) {
            pairs.push((base, shifted));
        }
    }
    pairs
}

#[cfg(all(test, any(feature = "wayland", feature = "x11")))]
mod tests {
    use super::*;
    use xkbcommon::xkb;

    fn keymap(layout: &str) -> xkb::Keymap {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        xkb::Keymap::new_from_names(
            &context,
            "",
            "pc105",
            layout,
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("the layout compiles")
    }

    #[test]
    fn a_layout_lists_what_its_main_keys_type_with_shift() {
        let us = LinuxKeyboardLayout::from_keymap(&keymap("us"), 0).shifted_symbols();
        for pair in [('[', '{'), (']', '}'), ('\\', '|'), ('=', '+'), ('7', '&')] {
            assert!(us.contains(&pair), "US types {pair:?}: {us:?}");
        }
        assert!(us.contains(&('a', 'A')));
        assert!(
            !us.iter().any(|(base, _)| *base == '+'),
            "the keypad + isn't a main key: {us:?}"
        );
        let norwegian = LinuxKeyboardLayout::from_keymap(&keymap("no"), 0).shifted_symbols();
        assert!(norwegian.contains(&('7', '/')), "{norwegian:?}");
        assert!(!norwegian.contains(&('7', '&')), "{norwegian:?}");
    }

    fn reads(layout: &str, variant: &str, typed: &'static str) -> Vec<String> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let flags = xkb::KEYMAP_COMPILE_NO_FLAGS;
        let keymap =
            xkb::Keymap::new_from_names(&context, "", "pc105", layout, variant, None, flags)
                .expect("the layout compiles");
        LinuxKeyboardLayout::from_keymap(&keymap, 0)
            .mapper()
            .latin_equivalents(&Keystroke::parse(typed).unwrap())
            .iter()
            .map(|latin| {
                let shift = if latin.modifiers.shift { "shift-" } else { "" };
                format!("{shift}{}", latin.key)
            })
            .collect()
    }

    #[test]
    fn a_symbol_on_a_letter_key_reads_as_that_letter_only_without_latin_letters() {
        assert_eq!(reads("il", "", "ctrl-'"), ["w"]);
        assert_eq!(reads("il", "", "ctrl-/"), ["q"]);
        assert_eq!(reads("gr", "", "ctrl-;"), ["q"]);
        assert!(reads("gr", "", "ctrl-:").contains(&"shift-q".to_owned()));
        assert_eq!(reads("ru", "", "ctrl-}"), ["shift-]"], "Shift and ъ");
        assert!(reads("ara", "", "ctrl->").contains(&"shift-]".to_owned()));
        assert_eq!(reads("ara", "", "ctrl-÷"), ["shift-i"]);
        assert!(reads("il", "", "'").is_empty(), "typing is no shortcut");
        for (layout, variant) in [
            ("us", ""),
            ("us", "dvorak"),
            ("us", "dvp"),
            ("us", "colemak"),
            ("fr", ""),
            ("fr", "bepo"),
            ("de", "neo"),
            ("tr", "f"),
        ] {
            for typed in [
                "ctrl-'", "ctrl-,", "ctrl-.", "ctrl-;", "ctrl-/", "ctrl-:", "ctrl-}", "ctrl-<",
            ] {
                assert!(
                    reads(layout, variant, typed).is_empty(),
                    "{typed} on {layout} {variant}"
                );
            }
        }
    }

    #[test]
    fn a_layout_says_whether_its_letter_keys_type_latin() {
        for (layout, latin) in [
            ("us", true),
            ("fr", true),
            ("de", true),
            ("il", false),
            ("gr", false),
            ("ru", false),
            ("ara", false),
        ] {
            let layout_of = LinuxKeyboardLayout::from_keymap(&keymap(layout), 0);
            assert_eq!(layout_of.types_latin_letters(), latin, "{layout}");
        }
    }

    fn text_keymap(keys: &[(&str, u32, &str)]) -> xkb::Keymap {
        let keycodes: String = keys
            .iter()
            .map(|(name, code, _)| format!("<{name}> = {code};\n"))
            .collect();
        let symbols: String = keys
            .iter()
            .map(|(name, _, symbols)| format!("key <{name}> {{ {symbols} }};\n"))
            .collect();
        let text = format!(
            r#"xkb_keymap {{
                xkb_keycodes "t" {{ minimum = 8; maximum = 255; {keycodes} }};
                xkb_types "t" {{
                    type "ONE_LEVEL" {{
                        modifiers = none;
                        level_name[Level1] = "Any";
                    }};
                    type "TWO_LEVEL" {{
                        modifiers = Shift;
                        map[Shift] = Level2;
                        level_name[Level1] = "Base";
                        level_name[Level2] = "Shift";
                    }};
                }};
                xkb_compat "t" {{ }};
                xkb_symbols "t" {{ {symbols} }};
            }};"#
        );
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        xkb::Keymap::new_from_string(
            &context,
            text,
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("the keymap compiles")
    }

    #[test]
    fn a_one_level_key_counts_and_a_level_of_several_keysyms_does_not() {
        let keymap = text_keymap(&[
            ("AE12", 21, r#"type = "TWO_LEVEL", [ equal, plus ]"#),
            ("PLUS", 22, r#"type = "ONE_LEVEL", [ plus ]"#),
            (
                "AD11",
                34,
                r#"type = "TWO_LEVEL", [ bracketleft, { braceleft, braceright } ]"#,
            ),
        ]);
        let pairs = shifted_symbols(&keymap, 0);
        assert!(pairs.contains(&('=', '+')), "{pairs:?}");
        assert!(
            pairs.contains(&('+', '+')),
            "a one-level + key types + without Shift: {pairs:?}"
        );
        assert!(
            !pairs.contains(&('[', '{')),
            "a Shift level of two keysyms isn't one symbol: {pairs:?}"
        );
        assert!(pairs.contains(&('[', '[')), "{pairs:?}");
    }

    #[test]
    fn a_base_key_counts_when_its_shift_level_has_several_keysyms() {
        let keymap = text_keymap(&[
            ("AE12", 21, r#"type = "TWO_LEVEL", [ equal, plus ]"#),
            (
                "PLUS",
                22,
                r#"type = "TWO_LEVEL", [ plus, { asterisk, minus } ]"#,
            ),
        ]);
        let pairs = shifted_symbols(&keymap, 0);
        assert!(pairs.contains(&('=', '+')), "{pairs:?}");
        assert!(
            pairs.contains(&('+', '+')),
            "+ is typed without Shift although its Shift level has two keysyms: {pairs:?}"
        );
        assert!(!pairs.contains(&('+', '*')), "{pairs:?}");
    }
}
