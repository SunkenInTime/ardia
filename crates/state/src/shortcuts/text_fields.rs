use super::{Key, Platform, Shortcut};

impl Shortcut {
    pub const fn text_field_takes_first(&self, platform: Platform) -> bool {
        platform.is_mac()
            && self.modifiers.option
            && !self.modifiers.command
            && !self.modifiers.control
            && !self.modifiers.function
            && matches!(self.key, Key::Char(_) | Key::Space)
    }
}
