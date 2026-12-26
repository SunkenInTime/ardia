pub use crate::shortcuts::Platform;

pub const PLATFORM: Platform = Platform::current();

pub const fn computer(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Mac",
        Platform::Windows => "PC",
        Platform::Linux => "computer",
    }
}

pub const fn computer_title(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Mac",
        Platform::Windows => "PC",
        Platform::Linux => "Computer",
    }
}

pub const fn secret_store(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "your Keychain",
        Platform::Windows => "Windows protected storage",
        Platform::Linux => "your keyring",
    }
}

pub const fn file_manager(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Finder",
        Platform::Windows => "File Explorer",
        Platform::Linux => "Files",
    }
}

pub const fn show_in_file_manager(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Show in Finder",
        Platform::Windows => "Show in File Explorer",
        Platform::Linux => "Show in Files",
    }
}

pub const fn move_to_trash_label(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac | Platform::Linux => "Move to Trash",
        Platform::Windows => "Move to Recycle Bin",
    }
}

pub const fn trash_noun(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac | Platform::Linux => "Trash",
        Platform::Windows => "Recycle Bin",
    }
}

pub const fn app_icon_places(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Shown in the Dock and the app switcher.",
        Platform::Windows | Platform::Linux => {
            "Shown on Ardia's windows, in the taskbar and the app switcher."
        }
    }
}

pub const fn auto_update_title(platform: Platform) -> &'static str {
    match platform {
        Platform::Linux => "Download updates automatically",
        Platform::Mac | Platform::Windows => "Install updates automatically",
    }
}

pub const fn auto_update_explains(platform: Platform) -> &'static str {
    match platform {
        Platform::Linux => {
            "Downloads updates in the background where Ardia can install them itself."
        }
        Platform::Mac | Platform::Windows => "Installs updates on the next restart.",
    }
}

pub const fn alt_key_label(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "⌥",
        Platform::Windows | Platform::Linux => "Alt",
    }
}

pub const fn extension_folder_stays(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "The extension's folder stays on your Mac.",
        Platform::Windows | Platform::Linux => "The extension's folder stays on your computer.",
    }
}

pub const fn no_browsers_to_import(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "No other browsers with data to import were found on this Mac.",
        Platform::Windows | Platform::Linux => {
            "No other browsers with data to import were found on this computer."
        }
    }
}

pub const fn appearance_follows(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Appearance follows your Mac",
        Platform::Windows => "Appearance follows Windows",
        Platform::Linux => "Appearance follows your system",
    }
}

pub const fn report_leaves(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Exactly what leaves your Mac when you press Send. Only the title, description, kind and version go to the public GitHub issue."
        }
        Platform::Windows => {
            "Exactly what leaves your PC when you press Send. Only the title, description, kind and version go to the public GitHub issue."
        }
        Platform::Linux => {
            "Exactly what leaves your computer when you press Send. Only the title, description, kind and version go to the public GitHub issue."
        }
    }
}

pub const fn found_on_this_computer(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Found on this Mac",
        Platform::Windows => "Found on this PC",
        Platform::Linux => "Found on this computer",
    }
}

pub const fn open_at_login_approval(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Allow it in System Settings › General › Login Items.",
        Platform::Windows => "Allow it in Windows Settings › Apps › Startup.",
        Platform::Linux => "Allow it in your desktop's startup settings.",
    }
}

pub const fn import_part_not_answered(platform: Platform, key: bool) -> &'static str {
    match (platform, key) {
        (Platform::Mac, _) => {
            "{name} hasn't answered yet. Ardia is still waiting for: {part}. macOS may be asking for permission to read {name}'s data. If no answer comes, Ardia goes on without it."
        }
        (Platform::Linux, true) => {
            "{name} hasn't answered yet. Ardia is still waiting for: {part}. Your keyring may be asking you to unlock it. If no answer comes, Ardia goes on without it."
        }
        (Platform::Windows | Platform::Linux, _) => {
            "{name} hasn't answered yet. Ardia is still waiting for: {part}. Its data may be on a slow or disconnected drive. If no answer comes, Ardia goes on without it."
        }
    }
}

pub fn import_unlock_copy(
    platform: Platform,
    app: &str,
    service: &str,
    browser_name: &str,
    many: bool,
) -> (String, String) {
    match platform {
        Platform::Linux => (
            format!(
                "Some data is encrypted, so your keyring may ask you to unlock it to bring the data securely into {app}."
            ),
            format!(
                "{app} reads {browser_name}'s Safe Storage key from your keyring (GNOME Keyring, KWallet or another Secret Service): it's the key {browser_name} encrypts passwords, cookies, cards and open tabs with. Your data stays on this computer."
            ),
        ),
        Platform::Windows => (
            format!(
                "Some data is encrypted. Windows opens it for your user account, so {app} brings it in securely without asking for a password."
            ),
            format!(
                "{app} reads the key {browser_name} keeps in its Local State, sealed to your Windows account: it's the key {browser_name} encrypts passwords, cookies, cards and open tabs with. Your data stays on this PC."
            ),
        ),
        Platform::Mac => {
            let lead = if many {
                "Some data is encrypted, so macOS will ask for your computer password once for each selected profile."
                    .to_owned()
            } else {
                format!(
                    "Some data is encrypted, so macOS will ask for your computer password to bring it securely into {app}."
                )
            };
            let detail = format!(
                "macOS may ask whether {app} can use “{service}” from your keychain: it's the key {browser_name} encrypts passwords, cookies, cards and open tabs with. Click Allow. Your data stays on this Mac."
            );
            (lead, detail)
        }
    }
}

pub const fn os_name(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "macOS",
        Platform::Windows => "Windows",
        Platform::Linux => "Linux",
    }
}

pub const fn kept_on_this_computer(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Kept on this Mac",
        Platform::Windows => "Kept on this PC",
        Platform::Linux => "Kept on this computer",
    }
}

pub const fn synced_folder_examples(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "like one in iCloud Drive or Dropbox",
        Platform::Windows | Platform::Linux => "like OneDrive, Dropbox, Google Drive, or Syncthing",
    }
}

pub const fn recovery_kit_intro(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "If you don’t have access to the Mac on which you first turned on sync, you can still get your synced data on another Mac:"
        }
        Platform::Windows | Platform::Linux => {
            "If you don’t have access to the computer on which you first turned on sync, you can still get your synced data on another computer:"
        }
    }
}

pub const fn recovery_kit_moving_title(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Moving to a new Mac?",
        Platform::Windows | Platform::Linux => "Moving to a new computer?",
    }
}

pub const fn recovery_kit_moving_text(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Scan this code with your iPhone’s camera to copy the words, then paste them on the new Mac with Universal Clipboard."
        }
        Platform::Windows | Platform::Linux => {
            "Scan this code with your phone’s camera to copy the words, then paste them into Ardia on the new computer."
        }
    }
}

pub const COMPUTER: &str = computer(PLATFORM);
pub const COMPUTER_TITLE: &str = computer_title(PLATFORM);
pub const SECRET_STORE: &str = secret_store(PLATFORM);
pub const FILE_MANAGER: &str = file_manager(PLATFORM);
pub const SHOW_IN_FILE_MANAGER: &str = show_in_file_manager(PLATFORM);
pub const MOVE_TO_TRASH: &str = move_to_trash_label(PLATFORM);
pub const TRASH_NOUN: &str = trash_noun(PLATFORM);
pub const APP_ICON_PLACES: &str = app_icon_places(PLATFORM);
pub const AUTO_UPDATE_TITLE: &str = auto_update_title(PLATFORM);
pub const AUTO_UPDATE_EXPLAINS: &str = auto_update_explains(PLATFORM);
pub const ALT_KEY_LABEL: &str = alt_key_label(PLATFORM);
pub const OPEN_AT_LOGIN_APPROVAL: &str = open_at_login_approval(PLATFORM);
pub const OS_NAME: &str = os_name(PLATFORM);
pub const APPEARANCE_FOLLOWS: &str = appearance_follows(PLATFORM);
pub const REPORT_LEAVES: &str = report_leaves(PLATFORM);
pub const RECOVERY_KIT_INTRO: &str = recovery_kit_intro(PLATFORM);
pub const RECOVERY_KIT_MOVING_TITLE: &str = recovery_kit_moving_title(PLATFORM);
pub const RECOVERY_KIT_MOVING_TEXT: &str = recovery_kit_moving_text(PLATFORM);

pub const MAC_ONLY_WORDS: [&str; 8] = [
    "your Mac",
    "iCloud",
    "this Mac",
    "This Mac",
    "System Settings",
    "Finder",
    "Keychain",
    "macOS",
];

pub fn mac_only_words_in(text: &str) -> Vec<&'static str> {
    MAC_ONLY_WORDS
        .into_iter()
        .filter(|word| text.contains(word))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OTHERS: [Platform; 2] = [Platform::Windows, Platform::Linux];

    #[test]
    fn windows_and_linux_copy_never_names_mac_only_things() {
        for platform in OTHERS {
            let (unlock_lead, unlock_detail) =
                import_unlock_copy(platform, "Ardia", "Chrome Safe Storage", "Chrome", true);
            for text in [
                appearance_follows(platform),
                report_leaves(platform),
                computer(platform),
                computer_title(platform),
                secret_store(platform),
                file_manager(platform),
                show_in_file_manager(platform),
                move_to_trash_label(platform),
                trash_noun(platform),
                app_icon_places(platform),
                auto_update_title(platform),
                auto_update_explains(platform),
                alt_key_label(platform),
                extension_folder_stays(platform),
                no_browsers_to_import(platform),
                found_on_this_computer(platform),
                open_at_login_approval(platform),
                os_name(platform),
                kept_on_this_computer(platform),
                synced_folder_examples(platform),
                recovery_kit_intro(platform),
                recovery_kit_moving_title(platform),
                recovery_kit_moving_text(platform),
                &unlock_lead,
                &unlock_detail,
                &format!("this {}", computer(platform)),
                &format!("This {}", computer_title(platform)),
            ] {
                assert_eq!(
                    mac_only_words_in(text),
                    Vec::<&str>::new(),
                    "{platform:?}: {text}"
                );
                assert!(!text.contains("Mac"), "{platform:?}: {text}");
            }
        }
    }

    #[test]
    fn file_manager_and_trash_labels_fit_each_platform() {
        assert_eq!(show_in_file_manager(Platform::Mac), "Show in Finder");
        assert_eq!(move_to_trash_label(Platform::Mac), "Move to Trash");
        assert_eq!(trash_noun(Platform::Mac), "Trash");
        assert_eq!(alt_key_label(Platform::Mac), "⌥");

        assert_eq!(
            show_in_file_manager(Platform::Windows),
            "Show in File Explorer"
        );
        assert_eq!(
            move_to_trash_label(Platform::Windows),
            "Move to Recycle Bin"
        );
        assert_eq!(trash_noun(Platform::Windows), "Recycle Bin");
        assert_eq!(alt_key_label(Platform::Windows), "Alt");

        assert_eq!(show_in_file_manager(Platform::Linux), "Show in Files");
        assert_eq!(move_to_trash_label(Platform::Linux), "Move to Trash");
        assert_eq!(trash_noun(Platform::Linux), "Trash");
        assert_eq!(alt_key_label(Platform::Linux), "Alt");
    }

    #[test]
    fn the_mac_keeps_its_own_words() {
        assert_eq!(computer(Platform::Mac), "Mac");
        assert_eq!(secret_store(Platform::Mac), "your Keychain");
        assert_eq!(file_manager(Platform::Mac), "Finder");
        assert_eq!(kept_on_this_computer(Platform::Mac), "Kept on this Mac");
        assert!(synced_folder_examples(Platform::Mac).contains("iCloud Drive"));
    }

    #[test]
    fn the_recovery_kit_reads_exactly_as_written_on_each_platform() {
        let kit = |platform| {
            (
                recovery_kit_intro(platform),
                recovery_kit_moving_title(platform),
                recovery_kit_moving_text(platform),
            )
        };
        assert_eq!(
            kit(Platform::Mac),
            (
                "If you don’t have access to the Mac on which you first turned on sync, you can still get your synced data on another Mac:",
                "Moving to a new Mac?",
                "Scan this code with your iPhone’s camera to copy the words, then paste them on the new Mac with Universal Clipboard.",
            )
        );
        for platform in OTHERS {
            assert_eq!(
                kit(platform),
                (
                    "If you don’t have access to the computer on which you first turned on sync, you can still get your synced data on another computer:",
                    "Moving to a new computer?",
                    "Scan this code with your phone’s camera to copy the words, then paste them into Ardia on the new computer.",
                ),
                "{platform:?}"
            );
        }
    }

    #[test]
    fn the_current_platform_picks_its_own_copy() {
        assert_eq!(COMPUTER, computer(Platform::current()));
        assert_eq!(FILE_MANAGER, file_manager(Platform::current()));
        assert_eq!(MOVE_TO_TRASH, move_to_trash_label(Platform::current()));
        assert_eq!(TRASH_NOUN, trash_noun(Platform::current()));
        assert_eq!(RECOVERY_KIT_INTRO, recovery_kit_intro(Platform::current()));
        assert_eq!(
            RECOVERY_KIT_MOVING_TITLE,
            recovery_kit_moving_title(Platform::current())
        );
        assert_eq!(
            RECOVERY_KIT_MOVING_TEXT,
            recovery_kit_moving_text(Platform::current())
        );
        if !Platform::current().is_mac() {
            for text in [
                COMPUTER,
                COMPUTER_TITLE,
                SECRET_STORE,
                FILE_MANAGER,
                OS_NAME,
            ] {
                assert_eq!(mac_only_words_in(text), Vec::<&str>::new(), "{text}");
            }
        }
    }
}
