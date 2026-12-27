use std::collections::{HashMap, HashSet};

use ardia_state::ProfileId;
use ardia_ui::DownloadSettings;
use ardia_ui::host_data::HostTopics;
use serde_json::Value;

use crate::coordinator::AppCoordinator;

#[derive(Default)]
pub struct SettingsData {
    downloads: HashMap<ProfileId, DownloadSettings>,
    asked: HashSet<ProfileId>,
    waiting: HashSet<ProfileId>,
    generations: HashMap<ProfileId, u64>,
}

impl SettingsData {
    pub(crate) fn forget_profile(&mut self, profile: &ProfileId) -> bool {
        let had_downloads = self.downloads.remove(profile).is_some();
        let had_asked = self.asked.remove(profile);
        let had_waiting = self.waiting.remove(profile);
        let generation = self.generations.entry(profile.clone()).or_default();
        *generation = generation.wrapping_add(1);
        had_downloads || had_asked || had_waiting
    }

    fn generation(&self, profile: &ProfileId) -> u64 {
        self.generations.get(profile).copied().unwrap_or(0)
    }
}

pub fn download_settings_of(reply: &Value) -> Option<DownloadSettings> {
    let folder = reply.get("folder")?.as_str()?.to_owned();
    Some(DownloadSettings {
        folder,
        ask_where_to_save: reply
            .get("askWhereToSave")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        managed: reply
            .get("managed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

impl AppCoordinator {
    pub(crate) fn cached_download_settings(&self, profile: &ProfileId) -> Option<DownloadSettings> {
        let (cached, ask) = {
            let mut bridge = self.bridge.lock();
            let data = &mut bridge.settings_data;
            let cached = data.downloads.get(profile).cloned();
            (cached, data.asked.insert(profile.clone()))
        };
        if ask {
            self.fetch_download_settings(profile.clone());
        }
        cached
    }

    fn fetch_download_settings(&self, profile: ProfileId) {
        let initial_folder =
            crate::reconcile::canonical_profile_folder(&self.store().snapshot(), &profile);
        let initial_gen = self.bridge.lock().profile_generation(&profile);
        let me = self.weak();
        self.spawn(async move {
            let Some(me) = me.upgrade() else {
                return;
            };
            {
                let state = me.store().snapshot();
                if !state.profiles.contains_key(&profile)
                    || crate::reconcile::canonical_profile_folder(&state, &profile)
                        != initial_folder
                    || me.bridge.lock().profile_generation(&profile) != initial_gen
                {
                    return;
                }
            }
            let generation = me.bridge.lock().settings_data.generation(&profile);
            let (Some(engine), Some(dir)) = (me.engine(), me.service_profile_dir(&profile)) else {
                me.bridge
                    .lock()
                    .settings_data
                    .waiting
                    .insert(profile.clone());
                let _ = me.resolve_profile(&profile);
                return;
            };
            let expected_folder =
                crate::reconcile::canonical_profile_folder(&me.store().snapshot(), &profile);
            let expected_gen = me.bridge.lock().profile_generation(&profile);
            let reply = ardia_engine::Services::new(engine.as_ref(), &dir)
                .downloads()
                .settings()
                .await;
            let found = match reply {
                Ok(value) => download_settings_of(&value),
                Err(problem) => {
                    log::debug!("download settings for {profile} weren't read: {problem}");
                    None
                }
            };
            let emit = {
                let current_state = me.store().snapshot();
                let mut bridge = me.bridge.lock();
                if bridge.settings_data.generation(&profile) != generation
                    || !current_state.profiles.contains_key(&profile)
                    || crate::reconcile::canonical_profile_folder(&current_state, &profile)
                        != expected_folder
                    || bridge.profile_generation(&profile) != expected_gen
                {
                    false
                } else if bridge.profile_paths.get(&profile).map(String::as_str)
                    != Some(dir.as_str())
                {
                    bridge.settings_data.asked.remove(&profile);
                    true
                } else {
                    match found {
                        Some(found) => {
                            bridge.settings_data.downloads.insert(profile, found);
                        }
                        None => {
                            bridge.settings_data.asked.remove(&profile);
                        }
                    }
                    true
                }
            };
            if emit {
                me.signal.emit(HostTopics::SYNC);
            }
        });
    }

    pub(crate) fn ardia_offers_password_saving(&self, tab: &ardia_state::TabId) -> bool {
        let state = self.store().snapshot();
        state.tab(tab.as_str()).is_some_and(|listed| {
            ardia_ui::settings::extras::ardia_offers_password_saving(
                self,
                &state,
                &listed.profile_id,
            )
        })
    }

    pub(crate) fn engine_profile_flags(
        &self,
        profile: &ProfileId,
    ) -> Option<ardia_ui::ProfileFlags> {
        let id = self.resolve_profile(profile)?;
        let info = self.engine()?.profile_info(id).ok()?;
        Some(ardia_ui::ProfileFlags {
            passwords_offered: info.passwords_offered,
            addresses_autofilled: info.addresses_autofilled,
            cards_autofilled: info.cards_autofilled,
            preload_pages: info.preload_pages,
        })
    }

    pub(crate) fn write_profile_flag(
        &self,
        profile: &ProfileId,
        flag: ardia_ui::ProfileFlagKind,
        on: bool,
    ) {
        let (Some(id), Some(engine)) = (self.resolve_profile(profile), self.engine()) else {
            return;
        };
        let flag = match flag {
            ardia_ui::ProfileFlagKind::PasswordsOffered => {
                ardia_engine::ProfileFlag::PasswordsOffered
            }
            ardia_ui::ProfileFlagKind::AddressesAutofilled => {
                ardia_engine::ProfileFlag::AddressesAutofilled
            }
            ardia_ui::ProfileFlagKind::CardsAutofilled => {
                ardia_engine::ProfileFlag::CardsAutofilled
            }
            ardia_ui::ProfileFlagKind::PreloadPages => ardia_engine::ProfileFlag::PreloadPages,
        };
        let preload = flag == ardia_engine::ProfileFlag::PreloadPages;
        match engine.set_profile_flag(id, flag, on) {
            Err(problem) => log::debug!("profile flag for {profile} wasn't set: {problem}"),
            Ok(_) if preload => ardia_telemetry::counts::count(if on {
                "preload_pages_turned_on"
            } else {
                "preload_pages_turned_off"
            }),
            Ok(_) => {
                if let Ok(info) = engine.profile_info(id) {
                    note_autofill_toggle_kept(flag, on, &info);
                }
            }
        }
        self.signal.emit(HostTopics::SYNC);
    }

    pub(crate) fn note_profile_loaded(&self, profile: &ProfileId) {
        if !profile.is_incognito() {
            if let Some(plugins) = self.plugins_v3() {
                plugins.profiles_changed();
            }
            self.forget_waiting_histories(profile);
        }
        let (waited, waiting_new_tab) = {
            let mut bridge = self.bridge.lock();
            let waited = bridge.settings_data.waiting.remove(profile);
            if waited {
                bridge.settings_data.asked.remove(profile);
            }
            let waiting_new_tab = bridge.new_tab_pages.has_waiter(profile);
            (waited, waiting_new_tab)
        };
        if waited {
            self.fetch_download_settings(profile.clone());
        }
        if waiting_new_tab {
            self.fetch_extensions(profile);
        }
    }

    pub(crate) fn write_download_settings(
        &self,
        profiles: Vec<ProfileId>,
        folder: Option<String>,
        ask_where_to_save: Option<bool>,
    ) {
        {
            let mut bridge = self.bridge.lock();
            for profile in &profiles {
                if let Some(entry) = bridge.settings_data.downloads.get_mut(profile) {
                    if entry.managed {
                        continue;
                    }
                    if let Some(folder) = &folder {
                        entry.folder = folder.clone();
                    }
                    if let Some(ask) = ask_where_to_save {
                        entry.ask_where_to_save = ask;
                    }
                }
            }
        }
        self.signal.emit(HostTopics::SYNC);
        let me = self.weak();
        self.spawn(async move {
            let Some(me) = me.upgrade() else {
                return;
            };
            let Some(engine) = me.engine() else {
                return;
            };
            for profile in profiles {
                let Some(dir) = me.service_profile_dir(&profile) else {
                    continue;
                };
                let reply = ardia_engine::Services::new(engine.as_ref(), &dir)
                    .downloads()
                    .set_settings(folder.as_deref(), ask_where_to_save)
                    .await;
                if let Err(problem) = reply {
                    log::debug!("download settings for {profile} weren't saved: {problem}");
                }
                me.bridge.lock().settings_data.asked.remove(&profile);
                me.fetch_download_settings(profile);
            }
        });
    }
}

pub const AUTOFILL_TOGGLE_KEPT_EVENT: &str = "autofill_toggle_kept";

pub fn autofill_toggle_kept(
    flag: ardia_engine::ProfileFlag,
    asked: bool,
    info: &ardia_engine::ProfileInfo,
) -> Option<&'static str> {
    let (toggle, now) = match flag {
        ardia_engine::ProfileFlag::PasswordsOffered => ("passwords", info.passwords_offered),
        ardia_engine::ProfileFlag::AddressesAutofilled => ("addresses", info.addresses_autofilled),
        ardia_engine::ProfileFlag::CardsAutofilled => ("cards", info.cards_autofilled),
        ardia_engine::ProfileFlag::PreloadPages => return None,
    };
    (now != asked).then_some(toggle)
}

fn note_autofill_toggle_kept(
    flag: ardia_engine::ProfileFlag,
    asked: bool,
    info: &ardia_engine::ProfileInfo,
) {
    if let Some(toggle) = autofill_toggle_kept(flag, asked, info) {
        ardia_telemetry::capture(
            AUTOFILL_TOGGLE_KEPT_EVENT,
            serde_json::Map::from_iter([("toggle".to_owned(), serde_json::json!(toggle))]),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_autofill_toggle_the_engine_kept_is_reported_by_the_old_apps_name() {
        let info = ardia_engine::ProfileInfo {
            passwords_offered: true,
            addresses_autofilled: false,
            cards_autofilled: true,
            ..ardia_engine::ProfileInfo::default()
        };
        use ardia_engine::ProfileFlag::*;
        assert_eq!(
            autofill_toggle_kept(PasswordsOffered, false, &info),
            Some("passwords")
        );
        assert_eq!(autofill_toggle_kept(PasswordsOffered, true, &info), None);
        assert_eq!(
            autofill_toggle_kept(AddressesAutofilled, true, &info),
            Some("addresses")
        );
        assert_eq!(
            autofill_toggle_kept(CardsAutofilled, false, &info),
            Some("cards")
        );
        assert_eq!(autofill_toggle_kept(PreloadPages, true, &info), None);
    }

    #[test]
    fn download_settings_read_the_engine_reply() {
        let found = download_settings_of(&json!({
            "folder": "/Users/me/Downloads",
            "askWhereToSave": true,
            "managed": false
        }))
        .expect("settings");
        assert_eq!(found.folder, "/Users/me/Downloads");
        assert!(found.ask_where_to_save);
        assert!(!found.managed);
        assert!(download_settings_of(&json!({ "askWhereToSave": true })).is_none());
    }
}
