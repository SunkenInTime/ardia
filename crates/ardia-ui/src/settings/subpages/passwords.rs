use super::{Sheet, call, value};
use crate::settings::data::{SavedPassword, SettingsCall, SettingsQuery};
use crate::settings::{SettingsWindowView, data};
use ardia_state::ProfileId;
use gpui::Context;
use serde_json::Value;

pub(super) fn unlocked(view: &SettingsWindowView, profile: &ProfileId) -> bool {
    value(view, SettingsQuery::PasswordsUnlocked(profile.clone()))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub(crate) struct PasswordRow {
    pub(super) saved: SavedPassword,
    site_lower: String,
    username_lower: String,
}

impl PasswordRow {
    pub(crate) fn new(saved: SavedPassword) -> Self {
        PasswordRow {
            site_lower: format!("{}\n{}", saved.origin, data::host_label(&saved.origin))
                .to_lowercase(),
            username_lower: saved.username.to_lowercase(),
            saved,
        }
    }

    pub(crate) fn matches(&self, wanted: &str) -> bool {
        wanted.is_empty()
            || self.site_lower.contains(wanted)
            || self.username_lower.contains(wanted)
    }
}

pub(super) fn passwords_list(view: &SettingsWindowView, profile: &ProfileId) -> Vec<SavedPassword> {
    value(view, SettingsQuery::Passwords(profile.clone()))
        .map(|v| data::passwords_of(&v))
        .unwrap_or_default()
}

pub(super) fn reveal_password(view: &mut SettingsWindowView, cx: &mut Context<SettingsWindowView>) {
    let Some(Sheet::Password { profile, saved, .. }) = view.sub.sheet.clone() else {
        return;
    };
    let asked_for = profile.clone();
    view.sub.reveal_ticket += 1;
    let ticket = view.sub.reveal_ticket;
    call(
        view,
        SettingsCall::RevealPassword {
            profile,
            origin: saved.origin.clone(),
            username: saved.username.clone(),
        },
        cx,
        move |view, result, _| {
            if view.sub.reveal_ticket != ticket || !unlocked(view, &asked_for) {
                return;
            }
            let secret = result
                .ok()
                .and_then(|v| v.get("password").and_then(Value::as_str).map(str::to_owned));
            if let Some(Sheet::Password {
                profile: open_for,
                saved: open,
                revealed,
                ..
            }) = view.sub.sheet.as_mut()
                && *open_for == asked_for
                && *open == saved
            {
                *revealed = secret;
            }
        },
    );
}
