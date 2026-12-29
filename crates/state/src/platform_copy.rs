use crate::shortcuts::key_text;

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
                "Some data is encrypted. Where Windows can open it for your user account, {app} brings it in without asking you for a password."
            ),
            format!(
                "{app} reads the key {browser_name} keeps in its Local State, sealed to your Windows account. Your data stays on this PC."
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

pub const fn import_choose_subtitle(platform: Platform) -> &'static str {
    match platform {
        Platform::Windows => {
            "Import once and stay in your flow. Your bookmarks and history come with you, and your passwords where your old browser allows it."
        }
        Platform::Mac | Platform::Linux => {
            "Import once and stay in your flow. Your tabs, passwords, bookmarks and history come with you, and you stay signed in."
        }
    }
}

pub const fn import_unlock_subtitle(platform: Platform) -> &'static str {
    match platform {
        Platform::Windows => {
            "Ardia imports the logins and cards {browser} lets other apps read, so you don't have to enter those passwords again. Newer versions of some browsers keep them locked on Windows."
        }
        Platform::Mac | Platform::Linux => {
            "Ardia can securely import logins, cookies and cards from your previous browser, so you stay signed in and don't have to enter your passwords again."
        }
    }
}

pub const fn import_again_later(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "You can retry the import later from the app menu.",
        Platform::Windows | Platform::Linux => {
            "You can import again later in Settings › General › Import from another browser."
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

pub const fn appearance_follows(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Appearance follows your Mac",
        Platform::Windows => "Appearance follows Windows",
        Platform::Linux => "Appearance follows your system",
    }
}

pub const fn auto_appearance(platform: Platform, dark: bool) -> &'static str {
    match (platform, dark) {
        (Platform::Mac, true) => "Auto · Dark like your Mac",
        (Platform::Mac, false) => "Auto · Light like your Mac",
        (Platform::Windows, true) => "Auto · Dark like Windows",
        (Platform::Windows, false) => "Auto · Light like Windows",
        (Platform::Linux, true) => "Auto · Dark like your system",
        (Platform::Linux, false) => "Auto · Light like your system",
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

pub fn choose_sync_folder_detail(platform: Platform) -> String {
    format!(
        "Pick any folder that syncs across your devices, {}.",
        synced_folder_examples(platform)
    )
}

pub const fn sync_qr_note(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Click Show Code. On your iPhone, open Ardia, tap Sync With Computer, and scan the code. For another Mac, you can also scan it with your iPhone’s camera and paste the words there with Universal Clipboard."
        }
        Platform::Windows | Platform::Linux => {
            "Click Show Code. On your phone, open Ardia and scan the code. For another computer, enter the 24 words there instead."
        }
    }
}

pub fn sync_connect_subtitle(platform: Platform) -> String {
    format!(
        "On your other {}, open Ardia › Settings › General › Sync and choose the same sync folder. Then click Enter Recovery Phrase and enter the 24 words of your recovery phrase.",
        computer(platform)
    )
}

pub fn sync_stop_subtitle(platform: Platform) -> String {
    format!(
        "Syncing will stop on this device. To sync with your other devices again, you’ll need one that is still syncing, or the recovery phrase from your Recovery Kit. You can also set up sync from scratch in an empty folder. Everything on this {} stays as it is.",
        computer(platform)
    )
}

pub fn sync_delete_subtitle(platform: Platform) -> String {
    format!(
        "Would you also like to permanently delete your synced data from the sync folder? This will stop syncing on all your other devices too. To sync again, you’ll need to set up each device from scratch. Your data on each {} stays.",
        computer(platform)
    )
}

pub fn current_choose_sync_folder_detail() -> String {
    choose_sync_folder_detail(PLATFORM)
}

pub fn current_sync_connect_subtitle() -> String {
    sync_connect_subtitle(PLATFORM)
}

pub fn current_sync_stop_subtitle() -> String {
    sync_stop_subtitle(PLATFORM)
}

pub fn current_sync_delete_subtitle() -> String {
    sync_delete_subtitle(PLATFORM)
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

pub const fn daily_count_short(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Either way, Ardia sends one anonymous “opened today” count a day, with its version and macOS version and no persistent ID."
        }
        Platform::Windows => {
            "Either way, Ardia sends one anonymous “opened today” count a day, with its version, that it runs on Windows, and no OS version or persistent ID."
        }
        Platform::Linux => {
            "Either way, Ardia sends one anonymous “opened today” count a day, with its version, that it runs on Linux, and no OS version or persistent ID."
        }
    }
}

pub const fn sharing_footnote(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Sent to ardia.dev with a random ID made on this Mac, and kept on our own servers. No third parties. Turning this off stops it at once and deletes anything waiting to be sent. This setting doesn't sync."
        }
        Platform::Windows => {
            "Sent to ardia.dev with a random ID made on this PC, and kept on our own servers. No third parties. Turning this off stops it at once and deletes anything waiting to be sent. This setting doesn't sync."
        }
        Platform::Linux => {
            "Sent to ardia.dev with a random ID made on this computer, and kept on our own servers. No third parties. Turning this off stops it at once and deletes anything waiting to be sent. This setting doesn't sync."
        }
    }
}

pub const fn view_data_detail(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Saves the local copy to your Downloads folder and shows it in Finder.",
        Platform::Windows => {
            "Saves the local copy to your Downloads folder and shows it in File Explorer."
        }
        Platform::Linux => "Saves the local copy to your Downloads folder and shows it in Files.",
    }
}

pub const fn reset_body(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Ardia makes a new random ID. Anything sent from now on can't be tied to what was sent before, and the copy kept on this Mac is deleted."
        }
        Platform::Windows => {
            "Ardia makes a new random ID. Anything sent from now on can't be tied to what was sent before, and the copy kept on this PC is deleted."
        }
        Platform::Linux => {
            "Ardia makes a new random ID. Anything sent from now on can't be tied to what was sent before, and the copy kept on this computer is deleted."
        }
    }
}

pub const fn password_manager_apps_note(platform: Platform, in_applications: bool) -> &'static str {
    match platform {
        Platform::Linux => {
            "1Password, Bitwarden, KeePassXC and Proton Pass extensions connect to their desktop apps. For 1Password, add ardia on its own line to /etc/1password/custom_allowed_browsers (owned by root, writable only by root), then quit and reopen 1Password."
        }
        Platform::Windows => {
            "1Password, Bitwarden, KeePassXC and Proton Pass extensions connect to their desktop apps."
        }
        Platform::Mac if in_applications => {
            "1Password, Bitwarden, KeePassXC and Proton Pass extensions connect to their Mac apps. For 1Password, add Ardia once: in the 1Password app, open Settings › Browser › Add Browser and choose Ardia."
        }
        Platform::Mac => {
            "1Password, Bitwarden, KeePassXC and Proton Pass extensions connect to their Mac apps. For 1Password, move Ardia to your Applications folder and reopen it (1Password only connects to browsers there), then in the 1Password app open Settings › Browser › Add Browser and choose it."
        }
    }
}

pub const fn passwords_detail(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Saved on this Mac, separately for each profile, and encrypted with a key in your Keychain."
        }
        Platform::Windows => {
            "Saved on this PC, separately for each profile, and encrypted with a key in Windows protected storage."
        }
        Platform::Linux => {
            "Saved on this computer, separately for each profile, and encrypted with a key in your keyring."
        }
    }
}

pub const fn passwords_locked_detail(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Unlock with Touch ID or your login password to see them.",
        Platform::Windows => "Unlock with Windows Hello or your Windows password to see them.",
        Platform::Linux => "Unlock with your login password to see them.",
    }
}

pub const fn password_app_pairing_steps(platform: Platform, in_applications: bool) -> &'static str {
    match platform {
        Platform::Linux => {
            "The 1Password app unlocks its extension only in browsers it trusts. Until it trusts Ardia, the extension locks itself on its own timer. On Linux, 1Password trusts a browser once its name, ardia, is in /etc/1password/custom_allowed_browsers. Copy the command, run it in a terminal, then quit and reopen 1Password."
        }
        Platform::Mac | Platform::Windows if in_applications => {
            "The 1Password app unlocks its extension only in browsers it trusts. Until it trusts Ardia, the extension locks itself on its own timer. In the 1Password app, open Settings › Browser › Add Browser and choose Ardia."
        }
        Platform::Mac | Platform::Windows => {
            "The 1Password app unlocks its extension only in browsers it trusts. Until it trusts Ardia, the extension locks itself on its own timer. Move Ardia to your Applications folder and reopen it (1Password only connects to browsers there), then in the 1Password app open Settings › Browser › Add Browser and choose Ardia."
        }
    }
}

pub fn keys_for(text: &str, platform: Platform) -> String {
    if platform.is_mac() {
        return text.to_owned();
    }
    let text = text
        .replace("⌃Tab", "Ctrl+Tab")
        .replace("⌃1–⌃9", "⌥1–⌥9")
        .replace("⌘Q", "Ctrl+Shift+Q");
    key_text(&text, platform).into_owned()
}

pub fn tour_split_body(platform: Platform) -> String {
    let text = match platform {
        Platform::Mac => {
            "Drag a tab onto the page to split the window, or press ⌃⇧=. ⌃⇧] and ⌃⇧[ move between the panes."
        }
        Platform::Windows | Platform::Linux => {
            "Drag a tab onto the page to split the window, or press ⌘\\. ⌃⇧] and ⌃⇧[ move between the panes."
        }
    };
    key_text(text, platform).into_owned()
}

pub fn tour_done_body(platform: Platform) -> String {
    let text = match platform {
        Platform::Mac => {
            "Everything else is in the menu bar and in Settings (⌘,). You can take this tour again from the Help menu."
        }
        Platform::Windows => {
            "Everything else is in the ··· menu in the window's top corner and in Settings (Ctrl+,). To see this tour again, open the command bar and type \"Tool Tour\"."
        }
        Platform::Linux => {
            "Everything else is in the menu at the top of the window and in Settings (Ctrl+,). To see this tour again, open the command bar and type \"Tool Tour\"."
        }
    };
    key_text(text, platform).into_owned()
}

pub const fn capture_block_hint(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Click or drag to capture \u{b7} \u{2318}-scroll for a bigger or smaller block \u{b7} Esc to cancel"
        }
        Platform::Windows | Platform::Linux => {
            "Click or drag to capture \u{b7} Ctrl-scroll for a bigger or smaller block \u{b7} Esc to cancel"
        }
    }
}

pub const fn battery_low_says(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Pauses busy background tabs at 20% battery or in Low Power Mode.",
        Platform::Windows | Platform::Linux => {
            "Pauses busy background tabs at 20% battery or when battery saver is on."
        }
    }
}

pub const fn unplugged_says(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Pauses busy background tabs on battery or in Low Power Mode.",
        Platform::Windows | Platform::Linux => {
            "Pauses busy background tabs on battery or when battery saver is on."
        }
    }
}

pub const fn switch_to_tab_says(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Return goes to a tab you already have open when it matches what you type. Off, Return opens the page and the open tab is listed below it."
        }
        Platform::Windows | Platform::Linux => {
            "Enter goes to a tab you already have open when it matches what you type. When off, Enter opens the page and the open tab is listed below it."
        }
    }
}

pub fn current_import_unlock_copy(
    app: &str,
    service: &str,
    browser_name: &str,
    many: bool,
) -> (String, String) {
    import_unlock_copy(PLATFORM, app, service, browser_name, many)
}

pub const fn current_password_app_pairing_steps(in_applications: bool) -> &'static str {
    password_app_pairing_steps(PLATFORM, in_applications)
}

pub fn current_keys_for(text: &str) -> String {
    keys_for(text, PLATFORM)
}

pub const fn current_password_manager_apps_note(in_applications: bool) -> &'static str {
    password_manager_apps_note(PLATFORM, in_applications)
}

pub const fn sync_explains(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => "Keep your profiles, tabs and settings the same on every Mac.",
        Platform::Windows | Platform::Linux => {
            "Keep your profiles, tabs and settings the same on every computer."
        }
    }
}

pub const fn hidden_elements_note(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Hidden with View › Hide Element… (⇧⌘H). They stay hidden on every visit, subdomains included."
        }
        Platform::Windows | Platform::Linux => {
            "Hidden with Hide Element… (⇧⌘H). They stay hidden on every visit, subdomains included."
        }
    }
}

pub const fn report_leaves(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Exactly what leaves your Mac when you press Send. Only the title, description, kind and version go to the public GitHub issue."
        }
        Platform::Windows => {
            "Exactly what leaves this PC when you press Send. Only the title, description, kind and version go to the public GitHub issue."
        }
        Platform::Linux => {
            "Exactly what leaves this computer when you press Send. Only the title, description, kind and version go to the public GitHub issue."
        }
    }
}

pub const fn theme_color_description(platform: Platform) -> &'static str {
    match platform {
        Platform::Mac => {
            "Left and right change hue. Up and down change lightness. Hold Option to move just this color. Press Return to edit its value."
        }
        Platform::Windows | Platform::Linux => {
            "Left and right change hue. Up and down change lightness. Hold Alt to move just this color. Press Enter to edit its value."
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
pub const SYNC_QR_NOTE: &str = sync_qr_note(PLATFORM);
pub const IMPORT_CHOOSE_SUBTITLE: &str = import_choose_subtitle(PLATFORM);
pub const IMPORT_UNLOCK_SUBTITLE: &str = import_unlock_subtitle(PLATFORM);
pub const IMPORT_AGAIN_LATER: &str = import_again_later(PLATFORM);
pub const OS_NAME: &str = os_name(PLATFORM);
pub const RECOVERY_KIT_INTRO: &str = recovery_kit_intro(PLATFORM);
pub const RECOVERY_KIT_MOVING_TITLE: &str = recovery_kit_moving_title(PLATFORM);
pub const RECOVERY_KIT_MOVING_TEXT: &str = recovery_kit_moving_text(PLATFORM);
pub const KEPT_ON_THIS_COMPUTER: &str = kept_on_this_computer(PLATFORM);
pub const DAILY_COUNT_SHORT: &str = daily_count_short(PLATFORM);
pub const SHARING_FOOTNOTE: &str = sharing_footnote(PLATFORM);
pub const VIEW_DATA_DETAIL: &str = view_data_detail(PLATFORM);
pub const RESET_BODY: &str = reset_body(PLATFORM);
pub const PASSWORDS_DETAIL: &str = passwords_detail(PLATFORM);
pub const PASSWORDS_LOCKED_DETAIL: &str = passwords_locked_detail(PLATFORM);
pub const CAPTURE_BLOCK_HINT: &str = capture_block_hint(PLATFORM);
pub const EXTENSION_FOLDER_STAYS: &str = extension_folder_stays(PLATFORM);
pub const NO_BROWSERS_TO_IMPORT: &str = no_browsers_to_import(PLATFORM);
pub const FOUND_ON_THIS_COMPUTER: &str = found_on_this_computer(PLATFORM);
pub const BATTERY_LOW_SAYS: &str = battery_low_says(PLATFORM);
pub const UNPLUGGED_SAYS: &str = unplugged_says(PLATFORM);
pub const SWITCH_TO_TAB_SAYS: &str = switch_to_tab_says(PLATFORM);
pub const SYNC_EXPLAINS: &str = sync_explains(PLATFORM);
pub const HIDDEN_ELEMENTS_NOTE: &str = hidden_elements_note(PLATFORM);
pub const REPORT_LEAVES: &str = report_leaves(PLATFORM);
pub const THEME_COLOR_DESCRIPTION: &str = theme_color_description(PLATFORM);
pub const APPEARANCE_FOLLOWS: &str = appearance_follows(PLATFORM);
pub const AUTO_APPEARANCE: [&str; 2] = [
    auto_appearance(PLATFORM, false),
    auto_appearance(PLATFORM, true),
];

pub const MAC_ONLY_WORDS: [&str; 7] = [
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
                import_choose_subtitle(platform),
                import_unlock_subtitle(platform),
                import_again_later(platform),
                found_on_this_computer(platform),
                open_at_login_approval(platform),
                os_name(platform),
                appearance_follows(platform),
                auto_appearance(platform, true),
                auto_appearance(platform, false),
                kept_on_this_computer(platform),
                synced_folder_examples(platform),
                sync_qr_note(platform),
                &choose_sync_folder_detail(platform),
                &sync_connect_subtitle(platform),
                &sync_stop_subtitle(platform),
                &sync_delete_subtitle(platform),
                recovery_kit_intro(platform),
                recovery_kit_moving_title(platform),
                recovery_kit_moving_text(platform),
                daily_count_short(platform),
                sharing_footnote(platform),
                view_data_detail(platform),
                reset_body(platform),
                password_manager_apps_note(platform, true),
                password_manager_apps_note(platform, false),
                passwords_detail(platform),
                passwords_locked_detail(platform),
                &tour_split_body(platform),
                &tour_done_body(platform),
                capture_block_hint(platform),
                battery_low_says(platform),
                unplugged_says(platform),
                switch_to_tab_says(platform),
                sync_explains(platform),
                hidden_elements_note(platform),
                report_leaves(platform),
                theme_color_description(platform),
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
                for word in ["Low Power Mode", "Option", "Return", "View ›"] {
                    assert!(!text.contains(word), "{platform:?}: {text}");
                }
            }
        }
    }

    #[test]
    fn import_on_windows_promises_only_what_browsers_allow_and_names_a_place_that_exists() {
        for text in [
            import_choose_subtitle(Platform::Windows),
            import_unlock_subtitle(Platform::Windows),
        ] {
            assert!(
                !text.contains("signed in") && !text.contains("cookies"),
                "{text}"
            );
        }
        assert_eq!(
            import_choose_subtitle(Platform::Windows),
            "Import once and stay in your flow. Your bookmarks and history come with you, and your passwords where your old browser allows it."
        );
        assert!(import_unlock_subtitle(Platform::Windows).contains("lets other apps read"));
        for platform in OTHERS {
            assert!(!import_again_later(platform).contains("app menu"));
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
    fn the_sync_sheets_read_exactly_as_written_on_each_platform() {
        for (platform, written) in [
            (
                Platform::Mac,
                [
                    "Pick any folder that syncs across your devices, like one in iCloud Drive or Dropbox.",
                    "Click Show Code. On your iPhone, open Ardia, tap Sync With Computer, and scan the code. For another Mac, you can also scan it with your iPhone’s camera and paste the words there with Universal Clipboard.",
                    "On your other Mac, open Ardia › Settings › General › Sync and choose the same sync folder. Then click Enter Recovery Phrase and enter the 24 words of your recovery phrase.",
                    "Syncing will stop on this device. To sync with your other devices again, you’ll need one that is still syncing, or the recovery phrase from your Recovery Kit. You can also set up sync from scratch in an empty folder. Everything on this Mac stays as it is.",
                    "Would you also like to permanently delete your synced data from the sync folder? This will stop syncing on all your other devices too. To sync again, you’ll need to set up each device from scratch. Your data on each Mac stays.",
                ],
            ),
            (
                Platform::Windows,
                [
                    "Pick any folder that syncs across your devices, like OneDrive, Dropbox, Google Drive, or Syncthing.",
                    "Click Show Code. On your phone, open Ardia and scan the code. For another computer, enter the 24 words there instead.",
                    "On your other PC, open Ardia › Settings › General › Sync and choose the same sync folder. Then click Enter Recovery Phrase and enter the 24 words of your recovery phrase.",
                    "Syncing will stop on this device. To sync with your other devices again, you’ll need one that is still syncing, or the recovery phrase from your Recovery Kit. You can also set up sync from scratch in an empty folder. Everything on this PC stays as it is.",
                    "Would you also like to permanently delete your synced data from the sync folder? This will stop syncing on all your other devices too. To sync again, you’ll need to set up each device from scratch. Your data on each PC stays.",
                ],
            ),
            (
                Platform::Linux,
                [
                    "Pick any folder that syncs across your devices, like OneDrive, Dropbox, Google Drive, or Syncthing.",
                    "Click Show Code. On your phone, open Ardia and scan the code. For another computer, enter the 24 words there instead.",
                    "On your other computer, open Ardia › Settings › General › Sync and choose the same sync folder. Then click Enter Recovery Phrase and enter the 24 words of your recovery phrase.",
                    "Syncing will stop on this device. To sync with your other devices again, you’ll need one that is still syncing, or the recovery phrase from your Recovery Kit. You can also set up sync from scratch in an empty folder. Everything on this computer stays as it is.",
                    "Would you also like to permanently delete your synced data from the sync folder? This will stop syncing on all your other devices too. To sync again, you’ll need to set up each device from scratch. Your data on each computer stays.",
                ],
            ),
        ] {
            assert_eq!(
                [
                    choose_sync_folder_detail(platform),
                    sync_qr_note(platform).to_owned(),
                    sync_connect_subtitle(platform),
                    sync_stop_subtitle(platform),
                    sync_delete_subtitle(platform),
                ],
                written,
                "{platform:?}"
            );
        }
        let platform = Platform::current();
        assert_eq!(SYNC_QR_NOTE, sync_qr_note(platform));
        assert_eq!(
            [
                current_choose_sync_folder_detail(),
                current_sync_connect_subtitle(),
                current_sync_stop_subtitle(),
                current_sync_delete_subtitle(),
            ],
            [
                choose_sync_folder_detail(platform),
                sync_connect_subtitle(platform),
                sync_stop_subtitle(platform),
                sync_delete_subtitle(platform),
            ]
        );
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
    fn settings_data_copy_reads_exactly_as_written_on_each_platform() {
        let copy = |platform| {
            [
                kept_on_this_computer(platform),
                daily_count_short(platform),
                sharing_footnote(platform),
                view_data_detail(platform),
                reset_body(platform),
            ]
        };
        assert_eq!(
            copy(Platform::Mac),
            [
                "Kept on this Mac",
                "Either way, Ardia sends one anonymous “opened today” count a day, with its version and macOS version and no persistent ID.",
                "Sent to ardia.dev with a random ID made on this Mac, and kept on our own servers. No third parties. Turning this off stops it at once and deletes anything waiting to be sent. This setting doesn't sync.",
                "Saves the local copy to your Downloads folder and shows it in Finder.",
                "Ardia makes a new random ID. Anything sent from now on can't be tied to what was sent before, and the copy kept on this Mac is deleted.",
            ]
        );
        assert_eq!(
            copy(Platform::Windows),
            [
                "Kept on this PC",
                "Either way, Ardia sends one anonymous “opened today” count a day, with its version, that it runs on Windows, and no OS version or persistent ID.",
                "Sent to ardia.dev with a random ID made on this PC, and kept on our own servers. No third parties. Turning this off stops it at once and deletes anything waiting to be sent. This setting doesn't sync.",
                "Saves the local copy to your Downloads folder and shows it in File Explorer.",
                "Ardia makes a new random ID. Anything sent from now on can't be tied to what was sent before, and the copy kept on this PC is deleted.",
            ]
        );
        assert_eq!(
            copy(Platform::Linux),
            [
                "Kept on this computer",
                "Either way, Ardia sends one anonymous “opened today” count a day, with its version, that it runs on Linux, and no OS version or persistent ID.",
                "Sent to ardia.dev with a random ID made on this computer, and kept on our own servers. No third parties. Turning this off stops it at once and deletes anything waiting to be sent. This setting doesn't sync.",
                "Saves the local copy to your Downloads folder and shows it in Files.",
                "Ardia makes a new random ID. Anything sent from now on can't be tied to what was sent before, and the copy kept on this computer is deleted.",
            ]
        );
    }

    #[test]
    fn settings_passwords_copy_reads_exactly_as_written_on_each_platform() {
        let copy = |platform| {
            [
                passwords_detail(platform),
                passwords_locked_detail(platform),
                password_manager_apps_note(platform, true),
                password_manager_apps_note(platform, false),
            ]
        };
        assert_eq!(
            copy(Platform::Mac),
            [
                "Saved on this Mac, separately for each profile, and encrypted with a key in your Keychain.",
                "Unlock with Touch ID or your login password to see them.",
                "1Password, Bitwarden, KeePassXC and Proton Pass extensions connect to their Mac apps. For 1Password, add Ardia once: in the 1Password app, open Settings › Browser › Add Browser and choose Ardia.",
                "1Password, Bitwarden, KeePassXC and Proton Pass extensions connect to their Mac apps. For 1Password, move Ardia to your Applications folder and reopen it (1Password only connects to browsers there), then in the 1Password app open Settings › Browser › Add Browser and choose it.",
            ]
        );
        let windows_apps = "1Password, Bitwarden, KeePassXC and Proton Pass extensions connect to their desktop apps.";
        assert_eq!(
            copy(Platform::Windows),
            [
                "Saved on this PC, separately for each profile, and encrypted with a key in Windows protected storage.",
                "Unlock with Windows Hello or your Windows password to see them.",
                windows_apps,
                windows_apps,
            ]
        );
        let linux_apps = "1Password, Bitwarden, KeePassXC and Proton Pass extensions connect to their desktop apps. For 1Password, add ardia on its own line to /etc/1password/custom_allowed_browsers (owned by root, writable only by root), then quit and reopen 1Password.";
        assert_eq!(
            copy(Platform::Linux),
            [
                "Saved on this computer, separately for each profile, and encrypted with a key in your keyring.",
                "Unlock with your login password to see them.",
                linux_apps,
                linux_apps,
            ]
        );
    }

    #[test]
    fn password_app_pairing_steps_read_exactly_as_written_on_each_platform() {
        let in_applications = "The 1Password app unlocks its extension only in browsers it trusts. Until it trusts Ardia, the extension locks itself on its own timer. In the 1Password app, open Settings › Browser › Add Browser and choose Ardia.";
        let elsewhere = "The 1Password app unlocks its extension only in browsers it trusts. Until it trusts Ardia, the extension locks itself on its own timer. Move Ardia to your Applications folder and reopen it (1Password only connects to browsers there), then in the 1Password app open Settings › Browser › Add Browser and choose Ardia.";
        let linux = "The 1Password app unlocks its extension only in browsers it trusts. Until it trusts Ardia, the extension locks itself on its own timer. On Linux, 1Password trusts a browser once its name, ardia, is in /etc/1password/custom_allowed_browsers. Copy the command, run it in a terminal, then quit and reopen 1Password.";
        for (platform, written) in [
            (Platform::Mac, [in_applications, elsewhere]),
            (Platform::Windows, [in_applications, elsewhere]),
            (Platform::Linux, [linux, linux]),
        ] {
            assert_eq!(
                [true, false].map(|there| password_app_pairing_steps(platform, there)),
                written,
                "{platform:?}"
            );
        }
    }

    #[test]
    fn settings_keys_read_exactly_as_written_on_each_platform() {
        for (text, windows, linux) in [
            (
                "Quitting with ⌘Q",
                "Quitting with Ctrl+Shift+Q",
                "Quitting with Ctrl+Shift+Q",
            ),
            ("⌃Tab goes to", "Ctrl+Tab goes to", "Ctrl+Tab goes to"),
            (
                "⌃1–⌃9 switch.",
                "Alt+1–Alt+9 switch.",
                "Alt+1–Alt+9 switch.",
            ),
            (
                "⌃⌘M toggles it.",
                "Ctrl+Win+M toggles it.",
                "Ctrl+Super+M toggles it.",
            ),
            ("no keys here", "no keys here", "no keys here"),
        ] {
            assert_eq!(keys_for(text, Platform::Mac), text);
            assert_eq!(keys_for(text, Platform::Windows), windows);
            assert_eq!(keys_for(text, Platform::Linux), linux);
            assert_eq!(current_keys_for(text), keys_for(text, Platform::current()));
        }
    }

    #[test]
    fn tour_and_capture_copy_reads_exactly_as_written_on_each_platform() {
        for (platform, split, done, hint) in [
            (
                Platform::Mac,
                "Drag a tab onto the page to split the window, or press ⌃⇧=. ⌃⇧] and ⌃⇧[ move between the panes.",
                "Everything else is in the menu bar and in Settings (⌘,). You can take this tour again from the Help menu.",
                "Click or drag to capture · ⌘-scroll for a bigger or smaller block · Esc to cancel",
            ),
            (
                Platform::Windows,
                "Drag a tab onto the page to split the window, or press Ctrl+\\. Win+Shift+] and Win+Shift+[ move between the panes.",
                "Everything else is in the ··· menu in the window's top corner and in Settings (Ctrl+,). To see this tour again, open the command bar and type \"Tool Tour\".",
                "Click or drag to capture · Ctrl-scroll for a bigger or smaller block · Esc to cancel",
            ),
            (
                Platform::Linux,
                "Drag a tab onto the page to split the window, or press Ctrl+\\. Super+Shift+] and Super+Shift+[ move between the panes.",
                "Everything else is in the menu at the top of the window and in Settings (Ctrl+,). To see this tour again, open the command bar and type \"Tool Tour\".",
                "Click or drag to capture · Ctrl-scroll for a bigger or smaller block · Esc to cancel",
            ),
        ] {
            assert_eq!(tour_split_body(platform), split, "{platform:?}");
            assert_eq!(tour_done_body(platform), done, "{platform:?}");
            assert_eq!(capture_block_hint(platform), hint, "{platform:?}");
        }
    }

    #[test]
    fn import_and_extension_copy_reads_exactly_as_written_on_each_platform() {
        for (platform, folder, none, found) in [
            (
                Platform::Mac,
                "The extension's folder stays on your Mac.",
                "No other browsers with data to import were found on this Mac.",
                "Found on this Mac",
            ),
            (
                Platform::Windows,
                "The extension's folder stays on your computer.",
                "No other browsers with data to import were found on this computer.",
                "Found on this PC",
            ),
            (
                Platform::Linux,
                "The extension's folder stays on your computer.",
                "No other browsers with data to import were found on this computer.",
                "Found on this computer",
            ),
        ] {
            assert_eq!(extension_folder_stays(platform), folder, "{platform:?}");
            assert_eq!(no_browsers_to_import(platform), none, "{platform:?}");
            assert_eq!(found_on_this_computer(platform), found, "{platform:?}");
        }
    }

    #[test]
    fn a_quiet_import_reads_exactly_as_written_on_each_platform() {
        let mac = "{name} hasn't answered yet. Ardia is still waiting for: {part}. macOS may be asking for permission to read {name}'s data. If no answer comes, Ardia goes on without it.";
        let drive = "{name} hasn't answered yet. Ardia is still waiting for: {part}. Its data may be on a slow or disconnected drive. If no answer comes, Ardia goes on without it.";
        let keyring = "{name} hasn't answered yet. Ardia is still waiting for: {part}. Your keyring may be asking you to unlock it. If no answer comes, Ardia goes on without it.";
        for (platform, written) in [
            (Platform::Mac, [mac, mac]),
            (Platform::Windows, [drive, drive]),
            (Platform::Linux, [drive, keyring]),
        ] {
            assert_eq!(
                [false, true].map(|key| import_part_not_answered(platform, key)),
                written,
                "{platform:?}"
            );
        }
    }

    #[test]
    fn unlocking_an_import_reads_exactly_as_written_on_each_platform() {
        let mac_detail = "macOS may ask whether Ardia can use “Chrome Safe Storage” from your keychain: it's the key Chrome encrypts passwords, cookies, cards and open tabs with. Click Allow. Your data stays on this Mac.";
        let windows = (
            "Some data is encrypted. Where Windows can open it for your user account, Ardia brings it in without asking you for a password.",
            "Ardia reads the key Chrome keeps in its Local State, sealed to your Windows account. Your data stays on this PC.",
        );
        let linux = (
            "Some data is encrypted, so your keyring may ask you to unlock it to bring the data securely into Ardia.",
            "Ardia reads Chrome's Safe Storage key from your keyring (GNOME Keyring, KWallet or another Secret Service): it's the key Chrome encrypts passwords, cookies, cards and open tabs with. Your data stays on this computer.",
        );
        for (platform, many, (lead, detail)) in [
            (
                Platform::Mac,
                false,
                (
                    "Some data is encrypted, so macOS will ask for your computer password to bring it securely into Ardia.",
                    mac_detail,
                ),
            ),
            (
                Platform::Mac,
                true,
                (
                    "Some data is encrypted, so macOS will ask for your computer password once for each selected profile.",
                    mac_detail,
                ),
            ),
            (Platform::Windows, false, windows),
            (Platform::Windows, true, windows),
            (Platform::Linux, false, linux),
            (Platform::Linux, true, linux),
        ] {
            assert_eq!(
                import_unlock_copy(platform, "Ardia", "Chrome Safe Storage", "Chrome", many),
                (lead.to_owned(), detail.to_owned()),
                "{platform:?} {many}"
            );
        }
    }

    #[test]
    fn the_current_platform_picks_its_own_settings_copy() {
        let platform = Platform::current();
        for (current, expected) in [
            (KEPT_ON_THIS_COMPUTER, kept_on_this_computer(platform)),
            (DAILY_COUNT_SHORT, daily_count_short(platform)),
            (SHARING_FOOTNOTE, sharing_footnote(platform)),
            (VIEW_DATA_DETAIL, view_data_detail(platform)),
            (RESET_BODY, reset_body(platform)),
            (PASSWORDS_DETAIL, passwords_detail(platform)),
            (PASSWORDS_LOCKED_DETAIL, passwords_locked_detail(platform)),
            (CAPTURE_BLOCK_HINT, capture_block_hint(platform)),
            (EXTENSION_FOLDER_STAYS, extension_folder_stays(platform)),
            (NO_BROWSERS_TO_IMPORT, no_browsers_to_import(platform)),
            (FOUND_ON_THIS_COMPUTER, found_on_this_computer(platform)),
        ] {
            assert_eq!(current, expected);
        }
        for many in [true, false] {
            assert_eq!(
                current_import_unlock_copy("Ardia", "Chrome Safe Storage", "Chrome", many),
                import_unlock_copy(platform, "Ardia", "Chrome Safe Storage", "Chrome", many)
            );
        }
        for in_applications in [true, false] {
            assert_eq!(
                current_password_manager_apps_note(in_applications),
                password_manager_apps_note(platform, in_applications)
            );
            assert_eq!(
                current_password_app_pairing_steps(in_applications),
                password_app_pairing_steps(platform, in_applications)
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
