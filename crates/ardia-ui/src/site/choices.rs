use super::model::SettingValue;
use crate::settings::data::SITE_VALUES;

const ASK_ALLOW_BLOCK: &[SettingValue] =
    &[SettingValue::Ask, SettingValue::Allow, SettingValue::Block];
const ALLOW_BLOCK: &[SettingValue] = &[SettingValue::Allow, SettingValue::Block];

const NEVER_ASKS: [&str; 6] = [
    "popups",
    "sound",
    "autoplay",
    "javascript",
    "images",
    "cookies",
];

pub fn choices_for(kind: &str) -> &'static [SettingValue] {
    if NEVER_ASKS.contains(&kind) {
        ALLOW_BLOCK
    } else {
        ASK_ALLOW_BLOCK
    }
}

pub fn site_values_for(
    kind: &str,
) -> impl Iterator<Item = &'static (&'static str, &'static str)> + use<> {
    let choices = choices_for(kind);
    SITE_VALUES.iter().filter(move |(value, _)| {
        *value == "default" || choices.iter().any(|choice| choice.as_str() == *value)
    })
}
