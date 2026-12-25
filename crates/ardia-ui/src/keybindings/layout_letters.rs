use std::cell::Cell;

use ardia_state::BrowserState;
use ardia_state::shortcuts::{Platform, default_sources};

thread_local! {
    static LATIN: Cell<bool> = const { Cell::new(true) };
}

pub fn are_latin() -> bool {
    LATIN.get()
}

pub fn set_latin(latin: bool) {
    LATIN.set(latin);
}

pub fn is_bound(
    platform: Platform,
    state: &BrowserState,
    keys: &[String],
    little_ardia: bool,
) -> bool {
    let sources = default_sources(platform, &state.profile_order);
    let layer = super::hint_layer(platform);
    let map = super::resolve_bindings_on(&sources, &state.settings.shortcuts, &layer);
    let pressed = super::with_shifted_symbols(keys, map.layer());
    sources
        .iter()
        .filter(|source| {
            super::handled_by_platform_on(platform, &source.id)
                || super::bound_in_window(platform, &source.id, little_ardia)
        })
        .flat_map(|source| map.bindings(&source.id))
        .flat_map(|shortcut| super::keystrokes_on(platform, shortcut, map.layer()))
        .any(|keys| pressed.contains(&keys))
}

pub(super) fn follow(cx: &gpui::App) {
    set_latin(cx.keyboard_layout().types_latin_letters());
}
