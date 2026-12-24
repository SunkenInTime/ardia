use super::{SESSION, SessionData, SessionFiles};
use crate::ids::ProfileId;
use crate::json::Fields;
use crate::persistence::documents::{DocRead, read_versioned, write_versioned};
use crate::persistence::{DataDir, PersistError};
use crate::profiles::Profile;
use crate::state::ProfileMap;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub(crate) const UNLISTED_PROFILES: &str = "unlisted-profiles.json";
const UNLISTED_PROFILES_VERSION: u64 = 1;

#[derive(Clone, Debug, Default)]
pub(super) struct Unlisted {
    noting: bool,
    pub(super) on_disk: bool,
    had_folder: HashMap<ProfileId, bool>,
    noted: Option<Fields>,
}

pub(super) fn noted(dir: &DataDir) -> Result<Option<Fields>, PersistError> {
    match read_versioned(dir, UNLISTED_PROFILES, "version", UNLISTED_PROFILES_VERSION) {
        DocRead::Usable { mut doc, .. } => Ok(Some(match doc.shift_remove("profiles") {
            Some(Value::Object(rows)) => rows,
            _ => Fields::new(),
        })),
        DocRead::Unusable("unreadable") => Err(PersistError::Io(std::io::Error::other(
            "the profiles noted earlier can't be read",
        ))),
        DocRead::Missing | DocRead::Newer | DocRead::Unusable(_) => Ok(None),
    }
}

impl SessionData {
    pub(super) fn list_used_again(&mut self, noted: Fields, dir: &DataDir) {
        let place = |data: &str| {
            let folder = dir.profile_folder(data)?;
            Some(std::fs::canonicalize(&folder).unwrap_or(folder))
        };
        let listed = self.profiles.values();
        let in_use: HashSet<_> = listed.map(|p| place(&p.engine_profile())).collect();
        for (id, row) in noted {
            let Some(profile) = Profile::from_saved(&id, row, None) else {
                continue;
            };
            let folder = place(&profile.engine_profile());
            let made = folder
                .as_ref()
                .is_some_and(|folder| !matches!(folder.try_exists(), Ok(false)));
            if !made || in_use.contains(&folder) || self.profiles.contains_key(&profile.id) {
                continue;
            }
            self.orphaned_profile_data
                .retain(|left| place(left) != folder);
            self.data_to_delete
                .retain(|left| place(&left.data) != folder);
            if self.profiles.is_empty() {
                let first = Profile::default_profile();
                self.profiles.insert(first.id.clone(), first);
            }
            self.profile_order.push(profile.id.clone());
            self.profiles.insert(profile.id.clone(), profile);
        }
    }
}

impl SessionFiles {
    pub(crate) fn note_profiles_at_launch(&mut self, listed: &ProfileMap) {
        self.unlisted.noting = self.target_unusable && self.dir.profile_folder("").is_some();
        if !self.unlisted.noting {
            return;
        }
        for (id, profile) in listed {
            let folder = self.dir.profile_folder(&profile.engine_profile());
            let there = folder.is_some_and(|folder| matches!(folder.try_exists(), Ok(true)));
            self.unlisted.had_folder.insert(id.clone(), there);
        }
        let _ = self.note_profiles(listed, false);
    }

    pub(crate) fn note_profiles(
        &mut self,
        listed: &ProfileMap,
        session_saved: bool,
    ) -> Result<(), PersistError> {
        let replaced = session_saved && self.target == SESSION && !self.target_unusable;
        if !self.unlisted.noting {
            if replaced && self.unlisted.on_disk {
                self.dir.remove(UNLISTED_PROFILES)?;
                self.unlisted.on_disk = false;
            }
            return Ok(());
        }
        let before = match self.unlisted.noted.clone() {
            Some(rows) => rows,
            None => {
                let saved = noted(&self.dir)?;
                self.unlisted.on_disk |= saved.is_some();
                saved.unwrap_or_default()
            }
        };
        let mut rows = before.clone();
        let had_folder = &mut self.unlisted.had_folder;
        for (id, profile) in listed.iter().filter(|(id, _)| !id.is_incognito()) {
            if !*had_folder.entry(id.clone()).or_default() {
                let row = serde_json::to_value(&**profile).map_err(std::io::Error::other)?;
                rows.insert(id.to_string(), row);
            }
        }
        if session_saved {
            rows.retain(|id, _| {
                let id = ProfileId::new(id.as_str());
                !had_folder.contains_key(&id) || (!replaced && listed.contains_key(&id))
            });
        }
        if replaced && rows.is_empty() && self.unlisted.on_disk {
            self.dir.remove(UNLISTED_PROFILES)?;
        } else if rows != before {
            self.unlisted.on_disk |= write_versioned(
                &self.dir,
                UNLISTED_PROFILES,
                "version",
                UNLISTED_PROFILES_VERSION,
                json!({ "profiles": rows }),
            )?;
        }
        if replaced {
            self.unlisted = Unlisted::default();
        } else {
            self.unlisted.noted = Some(rows);
        }
        Ok(())
    }
}
