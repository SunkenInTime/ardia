use ardia_state::BrowserState;
use ardia_state::shortcuts::{ShiftLayer, Shortcut};

use super::{
    PageKeyReach, Platform, SAFE_MODE_COMMAND, default_sources, hint_layer, keystrokes_on,
    page_command_on, resolve_bindings_on, safe_mode_keys_on,
};

pub fn page_command_for_keys_on(
    platform: Platform,
    state: &BrowserState,
    keys: &[String],
    little_ardia: bool,
    reach: PageKeyReach,
) -> Option<String> {
    if keys.is_empty() {
        return None;
    }
    if !little_ardia
        && keys
            .iter()
            .any(|pressed| pressed.eq_ignore_ascii_case(safe_mode_keys_on(platform)))
    {
        return Some(SAFE_MODE_COMMAND.to_owned());
    }
    let sources = default_sources(platform, &state.profile_order);
    let map = resolve_bindings_on(&sources, &state.settings.shortcuts, &hint_layer(platform));
    page_command_on(platform, &sources, &map, keys, little_ardia, reach).or_else(|| {
        let closes = platform == Platform::Linux
            && keys
                .iter()
                .any(|pressed| matches!(pressed.as_str(), "ctrl-f4" | "alt-f4"));
        let yours = || {
            sources
                .iter()
                .flat_map(|source| map.bindings(&source.id))
                .any(|shortcut| types_one_of(platform, shortcut, map.layer(), keys))
        };
        (closes && !yours()).then(|| "closeTab".to_owned())
    })
}

pub fn is_default_key_on(platform: Platform, id: &str, keys: &[String]) -> bool {
    let layer = hint_layer(platform);
    default_sources(platform, &[])
        .iter()
        .filter(|source| source.id == id)
        .flat_map(|source| &source.keys)
        .any(|shortcut| types_one_of(platform, shortcut, &layer, keys))
}

fn types_one_of(
    platform: Platform,
    shortcut: &Shortcut,
    layer: &ShiftLayer,
    keys: &[String],
) -> bool {
    keystrokes_on(platform, shortcut, layer)
        .iter()
        .any(|typed| keys.contains(typed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f4_keys_only_chromium_had_on_linux_still_close_the_page_unless_you_use_them() {
        let mut state = BrowserState::default();
        let command = |state: &BrowserState, platform, keys: &str, little, reach| {
            page_command_for_keys_on(platform, state, &[keys.to_owned()], little, reach)
        };
        for reach in [PageKeyReach::Reserved, PageKeyReach::Unhandled] {
            for keys in ["ctrl-f4", "alt-f4"] {
                let on = |platform, little| command(&state, platform, keys, little, reach);
                for little in [false, true] {
                    let ran = on(Platform::Linux, little);
                    assert_eq!(ran.as_deref(), Some("closeTab"), "{keys}");
                }
                assert_eq!(on(Platform::Windows, false), None, "{keys} on Windows");
            }
            for keys in ["ctrl-shift-f4", "f4", "alt-shift-f4", "close", "new"] {
                let ran = command(&state, Platform::Linux, keys, false, reach);
                assert_eq!(ran, None, "{keys}");
            }
        }
        let own = Shortcut::parse_glyphs("⌘F4").expect("a shortcut");
        std::sync::Arc::make_mut(&mut state.settings)
            .shortcuts
            .insert("duplicateTab".to_owned(), own.to_stored());
        let own = |reach| command(&state, Platform::Linux, "ctrl-f4", false, reach);
        assert_eq!(
            own(PageKeyReach::Reserved),
            None,
            "the page gets your own command's keys first, and no tab closes"
        );
        assert_eq!(
            own(PageKeyReach::Unhandled).as_deref(),
            Some("duplicateTab")
        );
        for (id, little) in [("std:copy:", false), ("duplicateTab", true)] {
            let mut state = BrowserState::default();
            let keys = Shortcut::parse_glyphs("⌘F4").expect("a shortcut");
            std::sync::Arc::make_mut(&mut state.settings)
                .shortcuts
                .insert(id.to_owned(), keys.to_stored());
            for reach in [PageKeyReach::Reserved, PageKeyReach::Unhandled] {
                let ran = command(&state, Platform::Linux, "ctrl-f4", little, reach);
                assert_eq!(ran, None, "{id} has the key, so no tab closes");
            }
        }
    }

    #[test]
    fn a_command_knows_its_own_default_keys() {
        let default = |id, keys: &str| is_default_key_on(Platform::Linux, id, &[keys.to_owned()]);
        assert!(default("print", "ctrl-p"));
        assert!(default("findInPage", "ctrl-f"));
        assert!(!default("print", "ctrl-t"));
        assert!(!default("print", "ctrl-f"));
        assert!(!default("nope", "ctrl-p"));
    }
}
