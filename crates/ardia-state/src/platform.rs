pub use crate::shortcuts::Platform;

use crate::ids::ProfileId;
use crate::shortcuts::{Shortcut, ShortcutMap, ShortcutSource, default_sources};
use crate::state::BrowserState;

pub fn current_default_sources(profiles: &[ProfileId]) -> Vec<ShortcutSource> {
    default_sources(Platform::current(), profiles)
}

impl BrowserState {
    pub fn current_shortcut_map(&self) -> ShortcutMap {
        self.shortcut_map(Platform::current())
    }
}

impl Shortcut {
    pub fn current_format(&self) -> String {
        self.format(Platform::current())
    }

    pub fn current_search(text: &str) -> Option<Self> {
        Self::parse_search(text, Platform::current())
    }
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Mac, Platform::Windows, Platform::Linux];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChromeBackground {
    LiquidGlass,
    Mica,
    Opaque,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloatingWindowKind {
    Normal,
    Floating,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrimaryModifier {
    Command,
    Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlatformCapabilities(Platform);

impl PlatformCapabilities {
    pub const fn for_os(platform: Platform) -> Self {
        Self(platform)
    }

    pub const fn webkit_engine_option(self) -> bool {
        self.0.is_mac()
    }

    pub const fn reviews_captures(self) -> bool {
        !self.0.is_mac()
    }

    pub const fn pip_captions(self) -> bool {
        true
    }

    pub const fn unpacks_archives_unseen(self) -> bool {
        self.0.is_mac()
    }

    pub const fn shared_folder_menus(self) -> bool {
        self.0.is_mac()
    }

    pub const fn safari_import_tile(self) -> bool {
        self.0.is_mac()
    }

    pub const fn async_import_refresh(self) -> bool {
        !self.0.is_mac()
    }

    pub const fn updater_explains_not_set_up(self) -> bool {
        self.0.is_mac()
    }

    pub const fn address_bar_share(self) -> bool {
        self.0.is_mac()
    }

    pub const fn app_icon_tint(self) -> bool {
        self.0.is_mac()
    }

    pub const fn drag_website_header(self) -> bool {
        matches!(self.0, Platform::Mac | Platform::Windows)
    }

    pub const fn app_saves_frames(self) -> bool {
        !self.0.is_mac()
    }

    pub const fn window_frames_use_workspace_coordinates(self) -> bool {
        matches!(self.0, Platform::Windows)
    }

    pub const fn app_handles_undo_redo(self) -> bool {
        !self.0.is_mac()
    }

    pub const fn native_onboarding_desktop(self) -> bool {
        self.0.is_mac()
    }

    pub const fn toolbar_right_menu(self) -> bool {
        matches!(self.0, Platform::Linux)
    }

    pub const fn password_app_pairs_by_command(self) -> bool {
        matches!(self.0, Platform::Linux)
    }

    pub const fn sync_uses_icloud_drive(self) -> bool {
        self.0.is_mac()
    }

    pub const fn copies_recovery_words(self) -> bool {
        matches!(self.0, Platform::Mac | Platform::Windows)
    }

    pub const fn offers_the_safe_choice_as_cancel(self) -> bool {
        matches!(self.0, Platform::Linux)
    }

    pub const fn file_names_ignore_case(self) -> bool {
        matches!(self.0, Platform::Mac | Platform::Windows)
    }

    pub const fn answers_file_panels(self) -> bool {
        self.0.is_mac()
    }

    pub const fn notifier_knows_app_activity(self) -> bool {
        self.0.is_mac()
    }

    pub const fn mac_key_codes(self) -> bool {
        self.0.is_mac()
    }

    pub const fn file_stamps_show_every_change(self) -> bool {
        matches!(self.0, Platform::Mac | Platform::Linux)
    }

    pub const fn offers_middle_click_autoscroll(self) -> bool {
        self.0.is_mac()
    }

    pub const fn opens_links_in_installed_apps(self) -> bool {
        self.0.is_mac()
    }

    pub const fn save_dialog_picks_its_first_folder(self) -> bool {
        matches!(self.0, Platform::Windows)
    }

    pub const fn engine_uses_windows_profile_layout(self) -> bool {
        matches!(self.0, Platform::Windows)
    }

    pub const fn bundle_id_marks_a_release(self) -> bool {
        self.0.is_mac()
    }

    pub const fn launch_carries_an_activation_token(self) -> bool {
        matches!(self.0, Platform::Linux)
    }

    pub const fn mac_text_field_keys(self) -> bool {
        self.0.is_mac()
    }

    pub const fn copies_recovery_kit(self) -> bool {
        matches!(self.0, Platform::Mac | Platform::Windows)
    }

    pub const fn shares_recovery_kit(self) -> bool {
        self.0.is_mac()
    }

    pub const fn native_glass_switches(self) -> bool {
        self.0.is_mac()
    }

    pub const fn renames_hidden_groups_in_a_sheet(self) -> bool {
        self.0.is_mac()
    }

    pub const fn primary_modifier(self) -> PrimaryModifier {
        match self.0 {
            Platform::Mac => PrimaryModifier::Command,
            Platform::Windows | Platform::Linux => PrimaryModifier::Control,
        }
    }

    pub const fn keyboard_layout_lists_shifted_symbols(self) -> bool {
        !self.0.is_mac()
    }

    pub const fn reserves_menu_shortcuts_from_pages(self) -> bool {
        !self.0.is_mac()
    }

    pub const fn menu_handles_quit(self) -> bool {
        self.0.is_mac()
    }

    pub const fn reserves_switcher_chords_from_pages(self) -> bool {
        self.0.is_mac()
    }

    pub const fn option_types_characters(self) -> bool {
        self.0.is_mac()
    }

    pub const fn command_return_opens_a_new_tab(self) -> bool {
        self.0.is_mac()
    }

    pub const fn option_return_opens_a_new_tab(self) -> bool {
        !self.0.is_mac()
    }

    pub const fn alternate_submit_is_control_return(self) -> bool {
        !self.0.is_mac()
    }

    pub const fn prepares_updates_early(self) -> bool {
        self.0.is_mac()
    }

    pub const fn video_upscaling(self) -> bool {
        self.0.is_mac()
    }

    pub const fn app_menu_button(self) -> bool {
        !self.0.is_mac()
    }

    pub const fn keeps_windows_on_top(self, wayland: bool) -> bool {
        match self.0 {
            Platform::Mac | Platform::Windows => true,
            Platform::Linux => !wayland,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChromeProfile {
    pub chrome_background: ChromeBackground,
    pub floating_kind: FloatingWindowKind,
    pub inline_delete_profile_dialog: bool,
    pub alert_requires_display: bool,
    pub overlays_fade_over_pages: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EdgeStripOverPages {
    LeftToPage,
    InputRegion,
    PageHole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InputBehavior {
    pub wheel_burst_quiet_hold: bool,
    pub edge_strip_over_pages: EdgeStripOverPages,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlatformProfile {
    pub platform: Platform,
    pub capabilities: PlatformCapabilities,
    pub chrome: ChromeProfile,
    pub input: InputBehavior,
}

impl ChromeProfile {
    pub const fn for_os(platform: Platform) -> Self {
        Self {
            chrome_background: match platform {
                Platform::Mac => ChromeBackground::LiquidGlass,
                Platform::Windows => ChromeBackground::Mica,
                Platform::Linux => ChromeBackground::Opaque,
            },
            floating_kind: match platform {
                Platform::Linux => FloatingWindowKind::Floating,
                Platform::Mac | Platform::Windows => FloatingWindowKind::Normal,
            },
            inline_delete_profile_dialog: matches!(platform, Platform::Linux),
            alert_requires_display: matches!(platform, Platform::Linux),
            overlays_fade_over_pages: matches!(platform, Platform::Mac),
        }
    }
}

impl InputBehavior {
    pub const fn for_os(platform: Platform) -> Self {
        Self {
            wheel_burst_quiet_hold: matches!(platform, Platform::Linux),
            edge_strip_over_pages: match platform {
                Platform::Mac => EdgeStripOverPages::LeftToPage,
                Platform::Linux => EdgeStripOverPages::InputRegion,
                Platform::Windows => EdgeStripOverPages::PageHole,
            },
        }
    }
}

impl PlatformProfile {
    pub const fn for_os(platform: Platform) -> Self {
        Self {
            platform,
            capabilities: PlatformCapabilities::for_os(platform),
            chrome: ChromeProfile::for_os(platform),
            input: InputBehavior::for_os(platform),
        }
    }

    pub const fn current() -> Self {
        Self::for_os(Platform::current())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_profiles_capture_each_os_contract() {
        let mac = PlatformProfile::for_os(Platform::Mac);
        assert!(!mac.capabilities.app_saves_frames());
        assert!(!mac.capabilities.window_frames_use_workspace_coordinates());
        assert!(mac.capabilities.webkit_engine_option());
        assert!(!mac.capabilities.reviews_captures());
        assert!(mac.capabilities.pip_captions());
        assert!(mac.capabilities.unpacks_archives_unseen());
        assert!(mac.capabilities.shared_folder_menus());
        assert!(mac.capabilities.safari_import_tile());
        assert!(!mac.capabilities.async_import_refresh());
        assert!(mac.capabilities.updater_explains_not_set_up());
        assert!(!mac.capabilities.password_app_pairs_by_command());
        assert!(mac.capabilities.sync_uses_icloud_drive());
        assert!(mac.capabilities.copies_recovery_words());
        assert!(!mac.capabilities.offers_the_safe_choice_as_cancel());
        assert!(mac.capabilities.file_names_ignore_case());
        assert!(mac.capabilities.answers_file_panels());
        assert!(mac.capabilities.notifier_knows_app_activity());
        assert!(mac.capabilities.mac_key_codes());
        assert!(mac.capabilities.file_stamps_show_every_change());
        assert!(mac.capabilities.offers_middle_click_autoscroll());
        assert!(mac.capabilities.opens_links_in_installed_apps());
        assert!(!mac.capabilities.save_dialog_picks_its_first_folder());
        assert!(!mac.capabilities.engine_uses_windows_profile_layout());
        assert!(mac.capabilities.bundle_id_marks_a_release());
        assert!(!mac.capabilities.launch_carries_an_activation_token());
        assert!(mac.capabilities.mac_text_field_keys());
        assert!(mac.capabilities.copies_recovery_kit());
        assert!(mac.capabilities.shares_recovery_kit());
        assert!(mac.capabilities.native_glass_switches());
        assert!(mac.capabilities.renames_hidden_groups_in_a_sheet());
        assert_eq!(
            mac.capabilities.primary_modifier(),
            PrimaryModifier::Command
        );
        assert!(!mac.capabilities.keyboard_layout_lists_shifted_symbols());
        assert!(!mac.capabilities.reserves_menu_shortcuts_from_pages());
        assert!(mac.capabilities.menu_handles_quit());
        assert!(mac.capabilities.reserves_switcher_chords_from_pages());
        assert!(mac.capabilities.option_types_characters());
        assert!(!mac.capabilities.app_handles_undo_redo());
        assert!(mac.capabilities.command_return_opens_a_new_tab());
        assert!(!mac.capabilities.option_return_opens_a_new_tab());
        assert!(!mac.capabilities.alternate_submit_is_control_return());
        assert!(mac.capabilities.prepares_updates_early());
        assert!(mac.capabilities.video_upscaling());
        assert!(!mac.capabilities.app_menu_button());
        assert!(mac.capabilities.keeps_windows_on_top(false));
        assert!(mac.capabilities.keeps_windows_on_top(true));
        assert_eq!(mac.chrome.chrome_background, ChromeBackground::LiquidGlass);
        assert_eq!(mac.chrome.floating_kind, FloatingWindowKind::Normal);
        assert!(!mac.chrome.inline_delete_profile_dialog);
        assert!(!mac.chrome.alert_requires_display);
        assert!(mac.chrome.overlays_fade_over_pages);
        assert!(!mac.input.wheel_burst_quiet_hold);
        assert_eq!(
            mac.input.edge_strip_over_pages,
            EdgeStripOverPages::LeftToPage
        );

        let windows = PlatformProfile::for_os(Platform::Windows);
        assert!(!windows.capabilities.webkit_engine_option());
        assert!(windows.capabilities.reviews_captures());
        assert!(windows.capabilities.pip_captions());
        assert!(!windows.capabilities.unpacks_archives_unseen());
        assert!(!windows.capabilities.shared_folder_menus());
        assert!(!windows.capabilities.safari_import_tile());
        assert!(windows.capabilities.async_import_refresh());
        assert!(!windows.capabilities.updater_explains_not_set_up());
        assert!(!windows.capabilities.password_app_pairs_by_command());
        assert!(!windows.capabilities.sync_uses_icloud_drive());
        assert!(windows.capabilities.copies_recovery_words());
        assert!(!windows.capabilities.offers_the_safe_choice_as_cancel());
        assert!(windows.capabilities.file_names_ignore_case());
        assert!(!windows.capabilities.answers_file_panels());
        assert!(!windows.capabilities.notifier_knows_app_activity());
        assert!(!windows.capabilities.mac_key_codes());
        assert!(!windows.capabilities.file_stamps_show_every_change());
        assert!(!windows.capabilities.offers_middle_click_autoscroll());
        assert!(!windows.capabilities.opens_links_in_installed_apps());
        assert!(windows.capabilities.save_dialog_picks_its_first_folder());
        assert!(windows.capabilities.engine_uses_windows_profile_layout());
        assert!(!windows.capabilities.bundle_id_marks_a_release());
        assert!(!windows.capabilities.launch_carries_an_activation_token());
        assert!(!windows.capabilities.mac_text_field_keys());
        assert!(windows.capabilities.copies_recovery_kit());
        assert!(!windows.capabilities.shares_recovery_kit());
        assert!(!windows.capabilities.native_glass_switches());
        assert!(!windows.capabilities.renames_hidden_groups_in_a_sheet());
        assert_eq!(
            windows.capabilities.primary_modifier(),
            PrimaryModifier::Control
        );
        assert!(windows.capabilities.keyboard_layout_lists_shifted_symbols());
        assert!(windows.capabilities.reserves_menu_shortcuts_from_pages());
        assert!(!windows.capabilities.menu_handles_quit());
        assert!(!windows.capabilities.reserves_switcher_chords_from_pages());
        assert!(!windows.capabilities.option_types_characters());
        assert!(windows.capabilities.app_handles_undo_redo());
        assert!(!windows.capabilities.command_return_opens_a_new_tab());
        assert!(windows.capabilities.option_return_opens_a_new_tab());
        assert!(windows.capabilities.alternate_submit_is_control_return());
        assert!(!windows.capabilities.prepares_updates_early());
        assert!(!windows.capabilities.video_upscaling());
        assert!(windows.capabilities.app_menu_button());
        assert!(windows.capabilities.keeps_windows_on_top(false));
        assert!(windows.capabilities.keeps_windows_on_top(true));
        assert!(windows.capabilities.app_saves_frames());
        assert_eq!(windows.chrome.chrome_background, ChromeBackground::Mica);
        assert!(
            windows
                .capabilities
                .window_frames_use_workspace_coordinates()
        );
        assert_eq!(windows.chrome.floating_kind, FloatingWindowKind::Normal);
        assert!(!windows.chrome.inline_delete_profile_dialog);
        assert!(!windows.chrome.alert_requires_display);
        assert!(!windows.chrome.overlays_fade_over_pages);
        assert!(!windows.input.wheel_burst_quiet_hold);
        assert_eq!(
            windows.input.edge_strip_over_pages,
            EdgeStripOverPages::PageHole
        );

        let linux = PlatformProfile::for_os(Platform::Linux);
        assert!(!linux.capabilities.webkit_engine_option());
        assert!(linux.capabilities.reviews_captures());
        assert!(linux.capabilities.pip_captions());
        assert!(!linux.capabilities.unpacks_archives_unseen());
        assert!(!linux.capabilities.shared_folder_menus());
        assert!(!linux.capabilities.safari_import_tile());
        assert!(linux.capabilities.async_import_refresh());
        assert!(!linux.capabilities.updater_explains_not_set_up());
        assert!(linux.capabilities.password_app_pairs_by_command());
        assert!(!linux.capabilities.sync_uses_icloud_drive());
        assert!(!linux.capabilities.copies_recovery_words());
        assert!(linux.capabilities.offers_the_safe_choice_as_cancel());
        assert!(!linux.capabilities.file_names_ignore_case());
        assert!(!linux.capabilities.answers_file_panels());
        assert!(!linux.capabilities.notifier_knows_app_activity());
        assert!(!linux.capabilities.mac_key_codes());
        assert!(linux.capabilities.file_stamps_show_every_change());
        assert!(!linux.capabilities.offers_middle_click_autoscroll());
        assert!(!linux.capabilities.opens_links_in_installed_apps());
        assert!(!linux.capabilities.save_dialog_picks_its_first_folder());
        assert!(!linux.capabilities.engine_uses_windows_profile_layout());
        assert!(!linux.capabilities.bundle_id_marks_a_release());
        assert!(linux.capabilities.launch_carries_an_activation_token());
        assert!(!linux.capabilities.mac_text_field_keys());
        assert!(!linux.capabilities.copies_recovery_kit());
        assert!(!linux.capabilities.shares_recovery_kit());
        assert!(!linux.capabilities.native_glass_switches());
        assert!(!linux.capabilities.renames_hidden_groups_in_a_sheet());
        assert_eq!(
            linux.capabilities.primary_modifier(),
            PrimaryModifier::Control
        );
        assert!(linux.capabilities.keyboard_layout_lists_shifted_symbols());
        assert!(linux.capabilities.reserves_menu_shortcuts_from_pages());
        assert!(!linux.capabilities.menu_handles_quit());
        assert!(!linux.capabilities.reserves_switcher_chords_from_pages());
        assert!(!linux.capabilities.option_types_characters());
        assert!(linux.capabilities.app_handles_undo_redo());
        assert!(!linux.capabilities.command_return_opens_a_new_tab());
        assert!(linux.capabilities.option_return_opens_a_new_tab());
        assert!(linux.capabilities.alternate_submit_is_control_return());
        assert!(!linux.capabilities.prepares_updates_early());
        assert!(!linux.capabilities.video_upscaling());
        assert!(linux.capabilities.app_menu_button());
        assert!(linux.capabilities.keeps_windows_on_top(false));
        assert!(!linux.capabilities.keeps_windows_on_top(true));
        assert!(linux.capabilities.app_saves_frames());
        assert!(!linux.capabilities.window_frames_use_workspace_coordinates());
        assert_eq!(linux.chrome.chrome_background, ChromeBackground::Opaque);
        assert_eq!(linux.chrome.floating_kind, FloatingWindowKind::Floating);
        assert!(linux.chrome.inline_delete_profile_dialog);
        assert!(linux.chrome.alert_requires_display);
        assert!(!linux.chrome.overlays_fade_over_pages);
        assert!(linux.input.wheel_burst_quiet_hold);
        assert_eq!(
            linux.input.edge_strip_over_pages,
            EdgeStripOverPages::InputRegion
        );
    }

    #[test]
    fn current_profile_matches_current_platform() {
        assert_eq!(
            PlatformProfile::current(),
            PlatformProfile::for_os(Platform::current())
        );
    }

    #[test]
    fn current_shortcuts_match_current_platform() {
        let profiles = [ProfileId::new("default"), ProfileId::new("work")];
        assert_eq!(
            current_default_sources(&profiles),
            default_sources(Platform::current(), &profiles)
        );
        let state = BrowserState::default();
        let current = state.current_shortcut_map();
        let expected = state.shortcut_map(Platform::current());
        for source in current_default_sources(&state.profile_order) {
            assert_eq!(current.primary(&source.id), expected.primary(&source.id));
            for keys in &source.keys {
                let shown = keys.current_format();
                assert_eq!(shown, keys.format(Platform::current()));
                assert_eq!(
                    Shortcut::current_search(&shown),
                    Shortcut::parse_search(&shown, Platform::current())
                );
            }
        }
    }
}
