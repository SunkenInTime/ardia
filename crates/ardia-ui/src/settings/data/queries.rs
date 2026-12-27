use ardia_state::ProfileId;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SettingsQuery {
    Passwords(ProfileId),
    NeverSaved(ProfileId),
    PasswordsUnlocked(ProfileId),
    Addresses(ProfileId),
    Cards(ProfileId),
    SiteOrigins(ProfileId),
    Site(ProfileId, String),
    Zooms(ProfileId),
    Extensions(ProfileId),
    HiddenElements(ProfileId),
    SavedInstallId,
    ControlApprovals,
}

impl SettingsQuery {
    pub fn profile(&self) -> Option<&ProfileId> {
        Some(match self {
            SettingsQuery::Passwords(p)
            | SettingsQuery::NeverSaved(p)
            | SettingsQuery::PasswordsUnlocked(p)
            | SettingsQuery::Addresses(p)
            | SettingsQuery::Cards(p)
            | SettingsQuery::SiteOrigins(p)
            | SettingsQuery::Site(p, _)
            | SettingsQuery::Zooms(p)
            | SettingsQuery::Extensions(p)
            | SettingsQuery::HiddenElements(p) => p,
            SettingsQuery::SavedInstallId | SettingsQuery::ControlApprovals => return None,
        })
    }
}
