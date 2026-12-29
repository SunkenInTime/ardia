use std::ops::{BitOr, BitOrAssign};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct HostTopics(u16);

impl HostTopics {
    pub const NONE: HostTopics = HostTopics(0);
    pub const EXTENSIONS: HostTopics = HostTopics(1);
    pub const CAST: HostTopics = HostTopics(1 << 1);
    pub const IMPORT: HostTopics = HostTopics(1 << 2);
    pub const SYNC: HostTopics = HostTopics(1 << 3);
    pub const SITE: HostTopics = HostTopics(1 << 4);
    pub const PLUGINS: HostTopics = HostTopics(1 << 5);
    pub const PEOPLE: HostTopics = HostTopics(1 << 6);
    pub const PAGE: HostTopics = HostTopics(1 << 7);
    pub const FILE_ICONS: HostTopics = HostTopics(1 << 8);
    pub const UPDATES: HostTopics = HostTopics(1 << 9);
    pub const PICTURES: HostTopics = HostTopics(1 << 10);
    pub const MENU_CLOSED: HostTopics = HostTopics(1 << 11);
    pub const MENU_BAR: HostTopics = HostTopics(1 << 12);
    pub const PAGE_PRESSED: HostTopics = HostTopics(1 << 13);
    pub const APP_ICONS: HostTopics = HostTopics(1 << 14);
    pub const SWITCHER_KEYS: HostTopics = HostTopics(1 << 15);
    pub const ALL: HostTopics = HostTopics(u16::MAX);

    pub fn contains(self, other: HostTopics) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn intersects(self, other: HostTopics) -> bool {
        self.0 & other.0 != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn without(self, other: HostTopics) -> HostTopics {
        HostTopics(self.0 & !other.0)
    }
}

impl BitOr for HostTopics {
    type Output = HostTopics;

    fn bitor(self, other: HostTopics) -> HostTopics {
        HostTopics(self.0 | other.0)
    }
}

impl BitOrAssign for HostTopics {
    fn bitor_assign(&mut self, other: HostTopics) {
        self.0 |= other.0;
    }
}
