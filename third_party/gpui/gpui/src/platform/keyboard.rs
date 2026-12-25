use collections::HashMap;

use crate::{KeybindingKeystroke, Keystroke};

/// A trait for platform-specific keyboard layouts
pub trait PlatformKeyboardLayout {
    /// Get the keyboard layout ID, which should be unique to the layout
    fn id(&self) -> &str;
    /// Get the keyboard layout display name
    fn name(&self) -> &str;

    fn shifted_symbols(&self) -> Vec<(char, char)> {
        Vec::new()
    }

    #[allow(missing_docs)]
    fn types_latin_letters(&self) -> bool {
        true
    }
}

/// A trait for platform-specific keyboard mappings
pub trait PlatformKeyboardMapper {
    /// Map a key equivalent to its platform-specific representation
    fn map_key_equivalent(
        &self,
        keystroke: Keystroke,
        use_key_equivalents: bool,
    ) -> KeybindingKeystroke;
    /// Get the key equivalents for the current keyboard layout,
    /// only used on macOS
    fn get_key_equivalents(&self) -> Option<&HashMap<char, char>>;

    #[allow(missing_docs)]
    fn latin_equivalents(&self, _typed: &Keystroke) -> Vec<Keystroke> {
        Vec::new()
    }
}

#[allow(missing_docs)]
pub fn types_another_script(c: char) -> bool {
    c >= '\u{370}'
        && !c.is_control()
        && !matches!(
            c,
            '\u{384}'..='\u{385}'
                | '\u{1d00}'..='\u{1dbf}'
                | '\u{1e00}'..='\u{1eff}'
                | '\u{2000}'..='\u{2bff}'
                | '\u{2c60}'..='\u{2c7f}'
                | '\u{a700}'..='\u{a7ff}'
                | '\u{ab30}'..='\u{ab6f}'
                | '\u{e000}'..='\u{f8ff}'
                | '\u{fb00}'..='\u{fb06}'
                | '\u{ff00}'..='\u{ff5e}'
        )
}

/// A dummy implementation of the platform keyboard mapper
pub struct DummyKeyboardMapper;

impl PlatformKeyboardMapper for DummyKeyboardMapper {
    fn map_key_equivalent(
        &self,
        keystroke: Keystroke,
        _use_key_equivalents: bool,
    ) -> KeybindingKeystroke {
        KeybindingKeystroke::from_keystroke(keystroke)
    }

    fn get_key_equivalents(&self) -> Option<&HashMap<char, char>> {
        None
    }
}
