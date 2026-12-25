use super::{Variant, variant};

pub const SORT_TABS: &[Variant] = &[
    variant("site", "Sort Tabs by Site"),
    variant("title", "Sort Tabs by Title"),
];

pub(super) const APPEARANCE: &[Variant] = &[
    variant("auto", "Automatic")
        .bar("Use System Appearance")
        .symbol("circle.lefthalf.filled"),
    variant("light", "Light")
        .bar("Light Appearance")
        .symbol("sun.max"),
    variant("dark", "Dark")
        .bar("Dark Appearance")
        .symbol("moon"),
];

pub(super) const TAB_LAYOUTS: &[Variant] = &[
    variant("sidebarLeft", "Sidebar on Left").symbol("sidebar.left"),
    variant("sidebarRight", "Sidebar on Right").symbol("sidebar.right"),
    variant("top", "Top Tab Bar").symbol("menubar.rectangle"),
];

pub(super) const PINS: &[Variant] = &[
    variant("tile", "Move Pinned Tab to Top Apps"),
    variant("row", "Move to Top Apps"),
];

pub(super) const BOOKMARKS_BAR: &[Variant] = &[
    variant("always", "Always"),
    variant("newTab", "On New Tab Only"),
    variant("never", "Never"),
];

pub(super) const AUTOFILL: &[Variant] = &[
    variant("contact", "Contact…"),
    variant("passwords", "Passwords…"),
    variant("creditCard", "Credit Card…"),
];
