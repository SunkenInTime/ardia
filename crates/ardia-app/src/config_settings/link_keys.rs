use ardia_state::settings::{PeekModifier, Settings, SplitLinkModifier};

use super::{CONFIG_FILE, ConfigSettings};

pub(super) fn keep_link_keys_apart(out: &mut ConfigSettings, settings: &Settings) {
    let given = |key: &str| {
        out.values
            .iter()
            .find_map(|(k, v)| (k == key).then_some(v == "alt"))
    };
    let (peek, split) = (given("peekModifier"), given("splitLinkModifier"));
    if (peek.is_none() && split.is_none())
        || !peek.unwrap_or(settings.peek_modifier == PeekModifier::Alt)
        || !split.unwrap_or(settings.split_link_modifier == SplitLinkModifier::Alt)
    {
        return;
    }
    out.problems.push(format!(
        "{CONFIG_FILE}: peekModifier and splitLinkModifier can't both be alt; Peek keeps alt and split view uses altShift"
    ));
    out.values
        .retain(|(k, _)| k != "peekModifier" && k != "splitLinkModifier");
    out.values.push(("peekModifier".into(), "alt".into()));
    out.values
        .push(("splitLinkModifier".into(), "altShift".into()));
}
