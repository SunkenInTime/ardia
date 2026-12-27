#[cfg_attr(windows, path = "content_rules/windows.rs")]
#[cfg_attr(not(windows), path = "content_rules/platform.rs")]
pub(crate) mod content_rules;
#[cfg_attr(windows, path = "downloads/windows.rs")]
#[cfg_attr(not(windows), path = "downloads/platform.rs")]
pub(crate) mod downloads;
#[path = "dropdown.rs"]
pub mod dropdown;
#[path = "file_panel.rs"]
pub mod file_panel;
#[path = "host/platform.rs"]
pub(crate) mod host;
#[path = "link_menu.rs"]
pub mod link_menu;
#[path = "platform/locale.rs"]
pub(crate) mod locale;
#[path = "media/platform.rs"]
pub(crate) mod media;
#[path = "notification_hub.rs"]
pub mod notification_hub;
#[path = "notification_workers/platform.rs"]
pub(crate) mod notification_workers;
#[cfg_attr(windows, path = "page_file/windows.rs")]
#[cfg_attr(not(windows), path = "page_file/platform.rs")]
pub(crate) mod page_file;
#[cfg_attr(windows, path = "platform/passkeys_windows.rs")]
#[cfg_attr(not(windows), path = "platform/passkeys.rs")]
pub(crate) mod passkeys;
#[cfg_attr(windows, path = "services/windows.rs")]
#[cfg_attr(not(windows), path = "services/platform.rs")]
pub(crate) mod services;
#[path = "site_settings.rs"]
pub mod site_settings;
#[path = "site_sync/platform.rs"]
pub(crate) mod site_sync;

pub(crate) fn schedule_orphan_sweep(_has_drained: bool) {}

pub(crate) mod exports {
    pub use super::{dropdown, file_panel, link_menu, notification_hub, site_settings};
}

#[path = "context_menu"]
pub mod context_menu {
    mod builder;
    #[cfg(any(test, feature = "test-hooks"))]
    mod video_frame;
    #[cfg(any(test, feature = "test-hooks"))]
    pub use video_frame::*;

    include!("context_menu.rs");
}

#[path = "page"]
pub mod page {
    #[cfg(any(test, kani))]
    mod first_load;
    #[cfg(test)]
    mod fullscreen_retire;
    #[cfg(test)]
    mod history_step;
    #[cfg(test)]
    mod lost_step;
    #[cfg(test)]
    mod picture_queue;
    #[cfg_attr(windows, path = "windows/mod.rs")]
    mod platform;
    #[cfg(test)]
    mod stopped_load;

    include!("page/mod.rs");
}

#[path = "site_data"]
pub mod site_data {
    mod cookies;
    mod drm_storage;
    mod ledger;
    mod merge;
    #[cfg_attr(windows, path = "windows.rs")]
    mod platform;
    #[cfg(any(test, feature = "test-hooks"))]
    mod storage;
    mod writes;
    #[cfg(any(test, feature = "test-hooks"))]
    pub use storage::*;

    #[cfg(windows)]
    pub(crate) use platform::note_ported_origin;

    include!("site_data.rs");
}
