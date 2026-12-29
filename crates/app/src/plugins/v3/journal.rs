use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::contributions::{SCRIPTS_NAME, valid_name};
use super::manifest::valid_id;
use super::staging::{
    JOURNAL_FILE, MAX_JOURNAL_BYTES, MAX_JOURNAL_ENTRIES, MAX_PENDING_PATH, PENDING_TTL_MS,
    clean_profile, root, valid_extension_id, write_atomic,
};

pub const TOO_LARGE: &str = "the plugin extension journal would grow past its size limit";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Owned {
    pub plugin: String,
    pub name: String,
    pub profile: String,
    pub id: String,
    #[serde(default)]
    pub digest: String,
    #[serde(default)]
    pub crx: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub plugin: String,
    pub name: String,
    pub profile: String,
    #[serde(default)]
    pub expected_id: Option<String>,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub crx: bool,
    #[serde(default)]
    pub discard: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub landed: bool,
    #[serde(default)]
    pub since_ms: i64,
}

impl Pending {
    fn valid(&self) -> bool {
        valid_id(&self.plugin)
            && (valid_name(&self.name) || self.name == SCRIPTS_NAME)
            && clean_profile(&self.profile)
            && self.expected_id.as_deref().is_none_or(valid_extension_id)
            && (self.expected_id.is_some() || !self.discard)
            && self.path.len() <= MAX_PENDING_PATH
    }

    pub fn same_slot(&self, other: &Pending) -> bool {
        self.plugin == other.plugin
            && self.name == other.name
            && self.profile == other.profile
            && self.discard == other.discard
            && (!self.discard || self.expected_id == other.expected_id)
    }

    pub fn stale(&self, now_ms: i64) -> bool {
        now_ms.saturating_sub(self.since_ms) > PENDING_TTL_MS
    }
}

impl Owned {
    fn valid(&self) -> bool {
        valid_id(&self.plugin)
            && (valid_name(&self.name) || self.name == SCRIPTS_NAME)
            && clean_profile(&self.profile)
            && valid_extension_id(&self.id)
            && self.digest.len() <= 64
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    version: u32,
    owned: Vec<Owned>,
    pending: Vec<Pending>,
}

pub struct Journal {
    path: Option<PathBuf>,
    owned: Vec<Owned>,
    pending: Vec<Pending>,
    next_tag: u64,
    slot_tags: BTreeMap<(String, String, String), u64>,
}

pub fn encoded(owned: &[Owned], pending: &[Pending]) -> Result<Vec<u8>, String> {
    let stored = Stored {
        version: 1,
        owned: owned.to_vec(),
        pending: pending.to_vec(),
    };
    let bytes = serde_json::to_vec_pretty(&stored)
        .map_err(|error| format!("couldn't save the plugin extension journal ({error})"))?;
    if bytes.len() as u64 > MAX_JOURNAL_BYTES {
        return Err(TOO_LARGE.into());
    }
    Ok(bytes)
}

impl Journal {
    pub fn in_memory() -> Journal {
        Journal {
            path: None,
            owned: Vec::new(),
            pending: Vec::new(),
            next_tag: 0,
            slot_tags: BTreeMap::new(),
        }
    }

    pub fn load(data_dir: &Path) -> Journal {
        let path = root(data_dir).join(JOURNAL_FILE);
        let stored = crate::plugins::folders::read_regular_capped(&path, MAX_JOURNAL_BYTES)
            .ok()
            .and_then(|text| serde_json::from_str::<Stored>(&text).ok())
            .unwrap_or_default();
        Journal {
            path: Some(path),
            owned: stored
                .owned
                .into_iter()
                .filter(Owned::valid)
                .take(MAX_JOURNAL_ENTRIES)
                .collect(),
            pending: stored
                .pending
                .into_iter()
                .filter(Pending::valid)
                .take(MAX_JOURNAL_ENTRIES)
                .collect(),
            next_tag: 0,
            slot_tags: BTreeMap::new(),
        }
    }

    fn slot_key(pending: &Pending) -> (String, String, String) {
        (
            pending.plugin.clone(),
            pending.name.clone(),
            pending.profile.clone(),
        )
    }

    fn commit(&mut self, owned: Vec<Owned>, pending: Vec<Pending>) -> Result<(), String> {
        let bytes = encoded(&owned, &pending)?;
        self.owned = owned;
        self.pending = pending;
        self.slot_tags.retain(|key, _| {
            self.pending
                .iter()
                .any(|p| !p.discard && p.plugin == key.0 && p.name == key.1 && p.profile == key.2)
        });
        let Some(path) = self.path.as_ref() else {
            return Ok(());
        };
        write_atomic(path, &bytes)
            .map_err(|error| format!("couldn't save the plugin extension journal ({error})"))
    }

    pub fn pending(&self) -> &[Pending] {
        &self.pending
    }

    pub fn pending_of(&self, plugin: &str) -> Vec<Pending> {
        self.pending
            .iter()
            .filter(|pending| pending.plugin == plugin)
            .cloned()
            .collect()
    }

    pub fn plugins(&self) -> BTreeSet<String> {
        self.owned
            .iter()
            .map(|owned| owned.plugin.clone())
            .chain(self.pending.iter().map(|pending| pending.plugin.clone()))
            .collect()
    }

    pub fn holds(&self, plugin: &str) -> bool {
        self.owned.iter().any(|owned| owned.plugin == plugin)
            || self.pending.iter().any(|pending| pending.plugin == plugin)
    }

    pub fn begin(&mut self, pending: Pending) -> Result<(), String> {
        if !pending.valid() {
            return Err("the pending extension record isn't valid".into());
        }
        let is_discard = pending.discard;
        let key = Self::slot_key(&pending);
        let mut next = self.pending.clone();
        next.retain(|known| !known.same_slot(&pending));
        if next.len() >= MAX_JOURNAL_ENTRIES {
            return Err("too many plugin extensions are waiting to install".into());
        }
        next.push(pending);
        self.commit(self.owned.clone(), next)?;
        if !is_discard {
            self.next_tag += 1;
            self.slot_tags.insert(key, self.next_tag);
        }
        Ok(())
    }

    pub fn slot_tag(&self, slot: &Pending) -> Option<u64> {
        (!slot.discard)
            .then(|| self.slot_tags.get(&Self::slot_key(slot)).copied())
            .flatten()
    }

    pub fn land_late(
        &mut self,
        slot: &Pending,
        tag: Option<u64>,
        id: &str,
        preexisting: bool,
        now_ms: i64,
    ) -> Result<(), String> {
        let mismatched = slot.crx && slot.expected_id.as_deref() != Some(id);
        let same_request = tag.is_some() && self.slot_tag(slot) == tag;
        if preexisting && !self.owns(&slot.profile, id) {
            if same_request {
                self.settle(|known| !known.same_slot(slot) || known.landed)?;
            }
            return Ok(());
        }
        if mismatched {
            if self.owns(&slot.profile, id) {
                return Ok(());
            }
            let cleanup = Pending {
                expected_id: Some(id.to_owned()),
                discard: true,
                landed: true,
                ..slot.clone()
            };
            return if same_request {
                self.swap_pending(slot, cleanup)
            } else {
                self.begin(cleanup)
            };
        }
        if same_request {
            let confirmed = Pending {
                expected_id: slot.expected_id.clone().or_else(|| Some(id.to_owned())),
                landed: true,
                ..slot.clone()
            };
            return self.swap_pending(slot, confirmed);
        }
        if self.owns(&slot.profile, id) {
            return Ok(());
        }
        if let Some(existing) = self
            .pending
            .iter()
            .find(|known| known.same_slot(slot))
            .cloned()
        {
            if existing
                .expected_id
                .as_deref()
                .is_none_or(|expected| expected == id)
            {
                if !existing.landed {
                    let confirmed = Pending {
                        expected_id: existing.expected_id.clone().or_else(|| Some(id.to_owned())),
                        landed: true,
                        ..existing.clone()
                    };
                    return self.swap_pending(&existing, confirmed);
                }
                return Ok(());
            }
            let cleanup = Pending {
                expected_id: Some(id.to_owned()),
                discard: true,
                landed: true,
                since_ms: now_ms,
                ..slot.clone()
            };
            return self.begin(cleanup);
        }
        if slot.crx {
            let confirmed = Pending {
                expected_id: Some(id.to_owned()),
                landed: true,
                since_ms: now_ms,
                ..slot.clone()
            };
            return self.begin(confirmed);
        }
        Ok(())
    }

    pub fn cancel_late(&mut self, slot: &Pending, tag: Option<u64>) -> Result<(), String> {
        if tag.is_some() && self.slot_tag(slot) == tag {
            self.settle(|known| !known.same_slot(slot) || known.landed)?;
        }
        Ok(())
    }

    pub fn swap_pending(&mut self, gone: &Pending, next: Pending) -> Result<(), String> {
        if !next.valid() {
            return Err("the pending extension record isn't valid".into());
        }
        let mut list = self.pending.clone();
        list.retain(|known| !known.same_slot(gone) && !known.same_slot(&next));
        if list.len() >= MAX_JOURNAL_ENTRIES {
            return Err("too many plugin extensions are waiting to install".into());
        }
        list.push(next);
        self.commit(self.owned.clone(), list)
    }

    pub fn settle(&mut self, keep: impl Fn(&Pending) -> bool) -> Result<usize, String> {
        let next: Vec<Pending> = self.pending.iter().filter(|p| keep(p)).cloned().collect();
        let gone = self.pending.len() - next.len();
        if gone > 0 {
            self.commit(self.owned.clone(), next)?;
        }
        Ok(gone)
    }

    pub fn all(&self) -> &[Owned] {
        &self.owned
    }

    pub fn of(&self, plugin: &str) -> Vec<Owned> {
        self.owned
            .iter()
            .filter(|owned| owned.plugin == plugin)
            .cloned()
            .collect()
    }

    pub fn find(&self, plugin: &str, name: &str, profile: &str) -> Option<&Owned> {
        self.owned
            .iter()
            .find(|owned| owned.plugin == plugin && owned.name == name && owned.profile == profile)
    }

    pub fn ids_of(&self, plugin: &str, name: &str) -> BTreeSet<String> {
        self.owned
            .iter()
            .filter(|owned| owned.plugin == plugin && owned.name == name)
            .map(|owned| owned.id.clone())
            .collect()
    }

    pub fn owns(&self, profile: &str, id: &str) -> bool {
        self.owned
            .iter()
            .any(|owned| owned.profile == profile && owned.id == id)
    }

    pub fn record(&mut self, owned: Owned) -> Result<(), String> {
        if !owned.valid() {
            return Err("the extension record isn't valid".into());
        }
        let mut next = self.owned.clone();
        next.retain(|known| {
            !(known.plugin == owned.plugin
                && known.name == owned.name
                && known.profile == owned.profile)
        });
        if next.len() >= MAX_JOURNAL_ENTRIES {
            return Err("too many plugin extensions are installed".into());
        }
        next.push(owned);
        self.commit(next, self.pending.clone())
    }

    pub fn clear_digests(&mut self, plugin: &str) -> Result<(), String> {
        let mut next = self.owned.clone();
        for owned in next.iter_mut().filter(|owned| owned.plugin == plugin) {
            owned.digest.clear();
        }
        self.commit(next, self.pending.clone())
    }

    pub fn clear_named_digests(
        &mut self,
        plugin: &str,
        names: &BTreeSet<String>,
    ) -> Result<(), String> {
        let mut next = self.owned.clone();
        for owned in next
            .iter_mut()
            .filter(|owned| owned.plugin == plugin && names.contains(&owned.name))
        {
            owned.digest.clear();
        }
        self.commit(next, self.pending.clone())
    }

    pub fn forget(&mut self, keep: impl Fn(&Owned) -> bool) -> Result<usize, String> {
        let next: Vec<Owned> = self.owned.iter().filter(|o| keep(o)).cloned().collect();
        let gone = self.owned.len() - next.len();
        if gone > 0 {
            self.commit(next, self.pending.clone())?;
        }
        Ok(gone)
    }

    pub fn save(&self) -> Result<(), String> {
        let bytes = encoded(&self.owned, &self.pending)?;
        let Some(path) = self.path.as_ref() else {
            return Ok(());
        };
        write_atomic(path, &bytes)
            .map_err(|error| format!("couldn't save the plugin extension journal ({error})"))
    }
}
