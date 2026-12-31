use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use state::ProfileId;
use state::actions::Action;
use state::sync_engine::clocks::{ClockSource, Clocks};
use state::sync_engine::sync_core::SyncKeys;
use zeroize::Zeroizing;

use super::host::SyncHost;
use super::keys::{ENTROPY_BYTES, KeyState, KeyStore};
use super::store::{Effect, EffectOutcome, Outside};
use super::vault::{Ubiquity, Vault, is_dir};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Active {
    device: Option<String>,
    folder: Option<PathBuf>,
}

pub struct EngineOutside {
    host: SyncHost,
    key_store: Arc<dyn KeyStore>,
    keys: Arc<KeyState>,
    ubiquity: Arc<dyn Ubiquity>,
    data_dir: PathBuf,
    active: Mutex<Active>,
    unreachable: Mutex<HashSet<String>>,
    clocks: Mutex<ClockSource>,
}

pub(super) struct PreparedDelete {
    outside: Arc<EngineOutside>,
    pub(super) device: String,
    pub(super) folder: String,
    keys: Option<Arc<SyncKeys>>,
}

impl Outside for PreparedDelete {
    fn quitting(&self) -> bool {
        self.outside.quitting()
    }

    fn run(&self, effect: &Effect, at_launch: bool) -> EffectOutcome {
        if let Effect::DeleteChain { device, folder } = effect
            && !at_launch
            && device == &self.device
            && folder == &self.folder
        {
            if let Some(keys) = &self.keys {
                return self.outside.delete_with_key(folder, keys.clone());
            }
            if !self.outside.reachable(device) {
                return EffectOutcome::Later;
            }
            return match self.outside.key_for(device) {
                Ok(Some(keys)) => self.outside.delete_with_key(folder, keys),
                Ok(None) | Err(_) => EffectOutcome::Later,
            };
        }
        self.outside.run(effect, at_launch)
    }
}

impl super::SyncEngine {
    pub(super) fn prepare_delete(&self) -> Result<PreparedDelete, String> {
        let (device, folder) = {
            let doc = self.doc.lock();
            (doc.device_id.clone(), doc.folder.clone())
        };
        let missing = || {
            let target = if folder
                .as_deref()
                .and_then(state::sync_api::google_drive_account)
                .is_some()
            {
                "your sync data in Google Drive"
            } else {
                "the sync folder"
            };
            format!(
                "Your synced data wasn't deleted because this {}'s sync key is missing. Enter your recovery phrase first, or delete {target} by hand.",
                super::COMPUTER
            )
        };
        let device = device.ok_or_else(missing)?;
        let keys = match self.key_store.lookup(&device) {
            Ok(Some(entropy)) if entropy.len() == ENTROPY_BYTES => {
                Some(Arc::new(SyncKeys::new(&entropy[..])))
            }
            Ok(_) if self.key_store.reachable(&device) => return Err(missing()),
            Ok(_) | Err(_) => None,
        };
        let folder =
            folder.ok_or("Your synced data wasn't deleted because its location is missing.")?;
        Ok(PreparedDelete {
            outside: self.inner.lock().writer.outside().clone(),
            device,
            folder,
            keys,
        })
    }
}

fn same_folder(a: &Path, b: &Path) -> bool {
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    a == b || canonical(a) == canonical(b)
}

impl EngineOutside {
    pub fn new(
        host: SyncHost,
        key_store: Arc<dyn KeyStore>,
        keys: Arc<KeyState>,
        ubiquity: Arc<dyn Ubiquity>,
        data_dir: &Path,
    ) -> EngineOutside {
        EngineOutside {
            host,
            key_store,
            keys,
            ubiquity,
            data_dir: data_dir.to_path_buf(),
            active: Mutex::new(Active::default()),
            unreachable: Mutex::default(),
            clocks: Mutex::new(Arc::new(Clocks::read)),
        }
    }

    pub fn clock_source(&self) -> ClockSource {
        self.clocks.lock().clone()
    }

    pub fn clocks(&self) -> Clocks {
        self.clock_source()()
    }

    #[cfg(test)]
    pub fn run_on(&self, clocks: ClockSource) {
        *self.clocks.lock() = clocks;
    }

    pub fn using(&self, device: Option<&str>, folder: Option<&str>) {
        *self.active.lock() = Active {
            device: device.map(str::to_owned),
            folder: folder.map(PathBuf::from),
        };
    }

    pub fn key_for(&self, device: &str) -> Result<Option<Arc<SyncKeys>>, String> {
        let entropy = self.stored_key(device)?;
        Ok(entropy
            .filter(|entropy| entropy.len() == ENTROPY_BYTES)
            .map(|entropy| Arc::new(SyncKeys::new(&entropy[..]))))
    }

    fn stored_key(&self, device: &str) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        let stored = self.key_store.lookup(device);
        if stored.is_err() {
            self.unreachable.lock().insert(device.to_owned());
        }
        stored
    }

    fn reachable(&self, device: &str) -> bool {
        let reachable = self.key_store.reachable(device);
        if !reachable {
            log::warn!("[sync] the keyring is locked, so removing sync's key or data waits");
            self.unreachable.lock().insert(device.to_owned());
        }
        reachable
    }

    fn waits_for_next_launch(&self, device: &str, at_launch: bool) -> bool {
        self.unreachable.lock().contains(device) || (at_launch && !self.reachable(device))
    }

    fn forget_key(&self, device: &str, at_launch: bool) -> EffectOutcome {
        let waits = self.waits_for_next_launch(device, at_launch);
        if !waits {
            self.key_store.delete(device);
        }
        if self.active.lock().device.as_deref() == Some(device) {
            self.keys.set(None);
            super::owner_check::revoke();
            self.active.lock().device = None;
        }
        if waits || !self.reachable(device) {
            return EffectOutcome::Later;
        }
        match self.stored_key(device) {
            Ok(None) => EffectOutcome::Done,
            Ok(Some(_)) => {
                log::warn!("[sync] the old sync key couldn't be removed yet");
                EffectOutcome::Later
            }
            Err(problem) => {
                log::warn!("[sync] can't tell yet whether the old sync key is gone: {problem}");
                EffectOutcome::Later
            }
        }
    }

    fn in_use(&self, folder: &Path, chain: &Path) -> Option<bool> {
        let active = self.active.lock().folder.clone();
        let Some(active) = active.filter(|active| same_folder(active, folder)) else {
            return Some(false);
        };
        let keys = self.keys.keys()?;
        let mine = Vault::new(&active, keys, self.ubiquity.clone()).chain_path();
        Some(same_folder(&mine, chain))
    }

    fn delete_chain(&self, folder: &str, device: &str, at_launch: bool) -> EffectOutcome {
        if self.waits_for_next_launch(device, at_launch) {
            return EffectOutcome::Later;
        }
        let keys = match self.key_for(device) {
            Ok(Some(keys)) => keys,
            Ok(None) if !self.reachable(device) => return EffectOutcome::Later,
            Ok(None) => {
                log::warn!("[sync] the sync data can't be deleted without its key, so it stays");
                return EffectOutcome::Done;
            }
            Err(problem) => {
                log::warn!("[sync] deleting sync data waits for its key: {problem}");
                return EffectOutcome::Later;
            }
        };
        self.delete_with_key(folder, keys)
    }

    fn delete_with_key(&self, folder: &str, keys: Arc<SyncKeys>) -> EffectOutcome {
        if let Some(account) = state::sync_api::google_drive_account(folder) {
            let is_current = self.active.lock().folder.as_deref() == Some(Path::new(folder));
            if is_current {
                let Some(active) = self.keys.keys() else {
                    return EffectOutcome::Later;
                };
                if active.chain_tag() == keys.chain_tag() {
                    return EffectOutcome::Done;
                }
            }
            let session = super::drive::Credentials::for_directory(&self.data_dir, account);
            return match Vault::google_drive(keys, session).delete_chain() {
                Ok(()) => EffectOutcome::Done,
                Err(problem) => {
                    log::warn!("[sync] deleting Google Drive sync data is pending: {problem}");
                    EffectOutcome::Later
                }
            };
        }
        let vault = Vault::new(Path::new(folder), keys, self.ubiquity.clone());
        let Some(in_use) = self.in_use(Path::new(folder), &vault.chain_path()) else {
            return EffectOutcome::Later;
        };
        if in_use {
            log::warn!("[sync] sync was set up again on this data, so it stays");
            telemetry::counts::count("sync_chain_deletes_skipped_for_rejoin");
            return EffectOutcome::Done;
        }
        if !is_dir(Path::new(folder)) {
            return EffectOutcome::Later;
        }
        match vault.delete_chain() {
            Ok(()) => EffectOutcome::Done,
            Err(problem) => {
                log::warn!("[sync] deleting sync data failed: {problem}");
                EffectOutcome::Later
            }
        }
    }

    fn create_profile(&self, profile: &str, details: &serde_json::Value) -> EffectOutcome {
        let state = self.host.state();
        let id = ProfileId::new(profile);
        if state.sync_retired().iter().any(|p| p == profile) {
            return EffectOutcome::Done;
        }
        if self.host.quitting() || self.host.app_shutting_down() {
            return EffectOutcome::Later;
        }
        if state.profiles.contains_key(&id) {
            super::links::finish_linked_profile(&self.host, &id, details);
            return EffectOutcome::Done;
        }
        if !super::links::reusable_id(&state, profile) {
            log::warn!("[sync] a profile from sync can't take its saved id, so it waits here");
            telemetry::counts::count("sync_profile_adds_moved");
            return EffectOutcome::Done;
        }
        if super::links::create_linked_profile(&self.host, &id, details) {
            EffectOutcome::Done
        } else {
            EffectOutcome::Later
        }
    }
}

impl Outside for EngineOutside {
    fn quitting(&self) -> bool {
        self.host.quitting()
    }

    fn run(&self, effect: &Effect, at_launch: bool) -> EffectOutcome {
        match effect {
            Effect::StoreMark { mark } => {
                if !self.host.quitting() {
                    self.host
                        .post_action(Action::SetSyncMark { mark: mark.clone() });
                }
                EffectOutcome::Done
            }
            Effect::ForgetRetired { profiles } => {
                self.host.post_action(Action::ForgetSyncRetired {
                    profiles: profiles.clone(),
                });
                EffectOutcome::Done
            }
            Effect::CreateProfile {
                profile, details, ..
            } => self.create_profile(profile, details),
            Effect::DeleteChain { folder, device } => self.delete_chain(folder, device, at_launch),
            Effect::ForgetDrive { account } => {
                let in_use = self
                    .active
                    .lock()
                    .folder
                    .as_deref()
                    .and_then(Path::to_str)
                    .and_then(state::sync_api::google_drive_account)
                    == Some(account.as_str());
                if in_use
                    || super::drive::Credentials::for_directory(&self.data_dir, account).forget()
                {
                    EffectOutcome::Done
                } else {
                    EffectOutcome::Later
                }
            }
            Effect::ForgetKey { device } => self.forget_key(device, at_launch),
        }
    }
}
