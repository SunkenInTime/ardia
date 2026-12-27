use ardia_state::platform::{Platform, PlatformCapabilities, PlatformProfile};

use super::rows::{Options, When};

pub use crate::platform_copy::keys_for;

pub const APP_ICON_PLACES: &str = crate::platform_copy::APP_ICON_PLACES;

pub const AUTO_UPDATE_TITLE: &str = crate::platform_copy::AUTO_UPDATE_TITLE;
pub(super) const AUTO_UPDATE_EXPLAINS: &str = crate::platform_copy::AUTO_UPDATE_EXPLAINS;

const CAPABILITIES: PlatformCapabilities = PlatformProfile::current().capabilities;

pub(super) const WINDOWS_ONLY: When = match PlatformProfile::current().platform {
    Platform::Windows => When::Always,
    _ => When::Unavailable,
};
pub(super) const CHROMIUM_ROOT: When = match PlatformProfile::current().platform {
    Platform::Windows => When::Unavailable,
    _ => When::Always,
};

pub(super) const APP_LINKS: When = if CAPABILITIES.opens_links_in_installed_apps() {
    When::Always
} else {
    When::Unavailable
};

pub(super) const fn address_bar_action_for(capabilities: PlatformCapabilities) -> Options {
    if capabilities.address_bar_share() {
        &[
            ("copyLink", "Copy Link"),
            ("bookmark", "Bookmark"),
            ("share", "Share"),
            ("findOnPage", "Find on Page"),
        ]
    } else {
        &[
            ("copyLink", "Copy Link"),
            ("bookmark", "Bookmark"),
            ("findOnPage", "Find on Page"),
        ]
    }
}

pub(super) const ADDRESS_BAR_ACTION: Options = address_bar_action_for(CAPABILITIES);

pub(super) const MIDDLE_CLICK: When = if CAPABILITIES.offers_middle_click_autoscroll() {
    When::Always
} else {
    When::Unavailable
};

pub(super) const PIP_CAPTIONS: When = if CAPABILITIES.pip_captions() {
    When::Always
} else {
    When::Unavailable
};

pub(super) const VIDEO_UPSCALING: When = if CAPABILITIES.video_upscaling() {
    When::Always
} else {
    When::Unavailable
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DesktopCapabilities {
    pub global_shortcut: bool,
    pub haptics: bool,
    pub keep_on_top: bool,
}

pub fn shown_keys(text: &str) -> gpui::SharedString {
    crate::platform_copy::current_keys_for(crate::i18n::tr(text)).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ardia_state::commands::Command;

    #[test]
    fn the_address_bar_offers_share_only_where_the_command_runs() {
        for platform in Platform::ALL {
            let offered = address_bar_action_for(PlatformCapabilities::for_os(platform))
                .iter()
                .any(|(value, _)| *value == "share");
            assert!(
                !offered || Command::Share.refusal_on(platform).is_none(),
                "{platform:?}"
            );
        }
        assert!(Command::Share.refusal_on(Platform::Linux).is_some());
    }
}
