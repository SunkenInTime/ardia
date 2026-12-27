use ardia_state::platform::{Platform, PlatformCapabilities, PlatformProfile};
use ardia_state::platform_copy::file_manager;

use crate::host::NativeMenuItem;

pub fn more_menu_items(has_data: bool, no_icloud: bool) -> Vec<NativeMenuItem> {
    let mut items = vec![
        NativeMenuItem::new("folder", "Choose Sync Folder…", "folder"),
        NativeMenuItem::separator(),
    ];
    if has_data {
        items.push(
            NativeMenuItem::new("new", "Set Up Without Another Device", "plus.app")
                .enabled(!no_icloud),
        );
    }
    items.push(NativeMenuItem::new(
        "phrase",
        "Enter Recovery Phrase…",
        "key",
    ));
    items
}

pub fn advanced_menu_items(locked: bool, folder_exists: bool) -> Vec<NativeMenuItem> {
    advanced_menu_items_on(PlatformProfile::current().platform, locked, folder_exists)
}

pub fn advanced_menu_items_on(
    platform: Platform,
    locked: bool,
    folder_exists: bool,
) -> Vec<NativeMenuItem> {
    let mut items =
        vec![NativeMenuItem::new("kit", "Save Recovery Kit…", "arrow.down.doc").enabled(!locked)];
    if !matches!(platform, Platform::Linux) {
        items
            .push(NativeMenuItem::new("copy", "Copy Recovery Code", "doc.on.doc").enabled(!locked));
    }
    items.extend([
        NativeMenuItem::separator(),
        NativeMenuItem::new("now", "Sync Now", "arrow.triangle.2.circlepath"),
        NativeMenuItem::new(
            "reveal",
            format!("Show Sync Folder in {}", file_manager(platform)),
            "folder",
        )
        .enabled(folder_exists),
        NativeMenuItem::separator(),
        NativeMenuItem::new("stop", "Stop Syncing…", "xmark.circle"),
    ]);
    items
}

pub fn kit_menu_items() -> Vec<NativeMenuItem> {
    kit_menu_items_on(PlatformProfile::current().platform)
}

pub fn kit_menu_items_on(platform: Platform) -> Vec<NativeMenuItem> {
    let offers = PlatformCapabilities::for_os(platform);
    let mut items = Vec::new();
    if offers.copies_recovery_kit() {
        items.push(NativeMenuItem::new("kitCopy", "Copy", "doc.on.doc"));
    }
    if offers.shares_recovery_kit() {
        items.push(NativeMenuItem::new(
            "kitShare",
            "Share…",
            "square.and.arrow.up",
        ));
    }
    if !items.is_empty() {
        items.push(NativeMenuItem::separator());
    }
    items.push(NativeMenuItem::new(
        "kitText",
        "Save as Text…",
        "doc.plaintext",
    ));
    items
}
