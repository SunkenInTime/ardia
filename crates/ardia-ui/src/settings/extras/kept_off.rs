use super::*;

pub fn autofill_note(view: &SettingsWindowView, row: &str) -> Option<SharedString> {
    let profile = panes::selected_profile(view).unwrap_or_else(|| panes::default_profile(view));
    match row {
        "profiles.cards" => kept_off_note(view, &profile, |flags| flags.cards_autofilled),
        "profiles.addresses" => kept_off_note(view, &profile, |flags| flags.addresses_autofilled),
        _ => handed_over(view, &profile)
            .map(|note| crate::i18n::tr(&note).to_owned())
            .or_else(|| kept_off_note(view, &profile, |flags| flags.passwords_offered)),
    }
    .map(SharedString::from)
}

pub fn privacy_controlling_extensions(extensions: &[InstalledExtension]) -> Vec<&str> {
    extensions
        .iter()
        .filter(|ext| ext.enabled && can_change_privacy_settings(ext))
        .map(|ext| ext.name.as_str())
        .collect()
}

fn can_change_privacy_settings(ext: &InstalledExtension) -> bool {
    match &ext.api_permissions {
        Some(apis) => apis.iter().any(|api| api == "privacy"),
        None => ext
            .permissions
            .iter()
            .any(|p| p == ardia_state::extension_rules::PRIVACY_WARNING),
    }
}

fn kept_off_note(
    view: &SettingsWindowView,
    profile: &ProfileId,
    on: impl Fn(&crate::host::ProfileFlags) -> bool,
) -> Option<String> {
    let kept_off = view
        .host
        .profile_flags(profile)
        .is_some_and(|flags| !on(&flags));
    if !kept_off {
        return None;
    }
    let keepers = view.sub.memo.autofill_keepers.get(
        view.host.as_ref(),
        SettingsQuery::Extensions(profile.clone()),
        |value| {
            value
                .as_ref()
                .map(|value| {
                    privacy_controlling_extensions(&crate::settings::data::extensions_of(value))
                        .into_iter()
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        },
    );
    let names: Vec<&str> = keepers.iter().map(String::as_str).collect();
    kept_off_by_extensions_note(&names)
}
