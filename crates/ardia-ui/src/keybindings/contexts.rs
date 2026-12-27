use std::rc::Rc;

use ardia_state::commands::Command;
use gpui::KeyBindingContextPredicate;

use super::{APP_CONTEXT, BROWSER_CONTEXT, LITTLE_CONTEXT};
use crate::little_search::own_shortcut::KEY_CONTEXT as SEARCH_BAR_CONTEXT;

pub(super) fn contexts_for(id: &str) -> &'static [&'static str] {
    match Command::parse_id(id) {
        Some((Command::SearchWithLittleArdia, _)) => &[APP_CONTEXT, SEARCH_BAR_CONTEXT],
        Some((command, _)) if command.is_app_wide() => &[APP_CONTEXT],
        Some((command, _)) if command.allowed_in_little_ardia() => {
            &[BROWSER_CONTEXT, LITTLE_CONTEXT]
        }
        Some(_) => &[BROWSER_CONTEXT],
        None => &[],
    }
}

pub(super) fn predicates() -> Vec<(&'static str, Rc<KeyBindingContextPredicate>)> {
    [
        APP_CONTEXT,
        BROWSER_CONTEXT,
        LITTLE_CONTEXT,
        SEARCH_BAR_CONTEXT,
    ]
    .into_iter()
    .filter_map(|name| {
        KeyBindingContextPredicate::parse(name)
            .ok()
            .map(|predicate| (name, Rc::new(predicate)))
    })
    .collect()
}
