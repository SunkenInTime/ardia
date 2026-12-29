use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;

use super::recording::{Image, Op, Recorder, RecordingFs, Variant};

pub type Pins = BTreeMap<String, String>;
pub type Written = (String, String);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionState {
    pub profiles: BTreeMap<String, Pins>,
    pub mark: String,
    pub retired: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteOp {
    pub scope: String,
    pub key: String,
    pub value: Option<String>,
    pub device: String,
    pub n: u64,
}

#[derive(Clone, Debug, Default)]
pub struct VaultModel {
    pub chains: BTreeSet<String>,
    pub ops: Vec<RemoteOp>,
}

impl VaultModel {
    pub fn latest(&self, scope: &str, key: &str) -> Option<&RemoteOp> {
        self.ops
            .iter()
            .rev()
            .find(|op| op.scope == scope && op.key == key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ScopeView {
    pub sgen: Option<String>,
    pub records: BTreeMap<String, Option<String>>,
    pub base: BTreeMap<String, String>,
    pub rebasing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LinkView {
    pub profile: String,
    pub sync_id: String,
    pub sgen: Option<String>,
    pub enabled: bool,
    pub retiring: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub enabled: bool,
    pub device: Option<String>,
    pub setup: Option<String>,
    pub folder: Option<String>,
    pub links: Vec<LinkView>,
    pub scopes: BTreeMap<String, ScopeView>,
    pub mark: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Noted {
    pub at: usize,
    pub view: View,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub scope: String,
    pub key: String,
    pub value: Option<String>,
    pub after_launch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launched {
    Ready,
    Locked,
    Off,
    Paused(String),
}

pub struct World {
    pub data_dir: PathBuf,
    pub recorder: Recorder,
    pub fs: Arc<RecordingFs>,
    pub keychain: Mutex<BTreeMap<String, Vec<u8>>>,
    pub session: Mutex<SessionState>,
    pub session_saves: Mutex<Vec<SessionState>>,
    pub vault: Mutex<VaultModel>,
    pub noted: Mutex<Vec<Noted>>,
    pub user_deleted: Mutex<BTreeSet<(String, String)>>,
    pub published: Mutex<Vec<Published>>,
    pub relaunched: bool,
    pub key_lost: Mutex<bool>,
    pub violations: Mutex<Vec<super::super::invariants::Broken>>,
    pub user_wrote: Mutex<BTreeMap<Written, (usize, Option<String>)>>,
    ids: Mutex<u64>,
}

impl World {
    pub fn new(data_dir: &Path) -> World {
        let recorder = Recorder::default();
        World {
            data_dir: data_dir.to_path_buf(),
            fs: Arc::new(RecordingFs::new(data_dir, recorder.clone())),
            recorder,
            keychain: Mutex::new(BTreeMap::new()),
            session: Mutex::new(SessionState {
                mark: "session-0".into(),
                ..SessionState::default()
            }),
            session_saves: Mutex::new(Vec::new()),
            vault: Mutex::new(VaultModel::default()),
            noted: Mutex::new(Vec::new()),
            user_deleted: Mutex::new(BTreeSet::new()),
            published: Mutex::new(Vec::new()),
            relaunched: false,
            key_lost: Mutex::new(false),
            violations: Mutex::new(Vec::new()),
            user_wrote: Mutex::new(BTreeMap::new()),
            ids: Mutex::new(0),
        }
    }

    pub fn id(&self, prefix: &str) -> String {
        let mut ids = self.ids.lock();
        *ids += 1;
        format!(
            "{prefix}-{}{}",
            if self.relaunched { "r" } else { "" },
            *ids
        )
    }

    pub fn outside(&self, what: &str) -> bool {
        self.recorder.step(Op::Outside(what.to_owned())).is_ok()
    }

    pub fn save_session(&self) {
        let now = self.session.lock().clone();
        self.session_saves.lock().push(now);
    }

    pub fn session_edit(&self, edit: impl FnOnce(&mut SessionState)) {
        edit(&mut self.session.lock());
        self.save_session();
    }

    pub fn user_sets(&self, profile: &str, key: &str, value: Option<&str>) {
        self.session_edit(|s| {
            let pins = s.profiles.entry(profile.to_owned()).or_default();
            match value {
                Some(value) => {
                    pins.insert(key.to_owned(), value.to_owned());
                }
                None => {
                    pins.remove(key);
                }
            }
        });
        let at = self.session_saves.lock().len();
        self.user_wrote.lock().insert(
            (profile.to_owned(), key.to_owned()),
            (at, value.map(str::to_owned)),
        );
        if value.is_none() {
            self.user_deleted
                .lock()
                .insert((profile.to_owned(), key.to_owned()));
        }
    }

    pub fn user_creates_profile(&self, profile: &str) {
        self.session_edit(|s| {
            s.profiles.entry(profile.to_owned()).or_default();
        });
    }

    pub fn user_deletes_profile(&self, profile: &str) {
        self.session_edit(|s| {
            s.profiles.remove(profile);
            if !s.retired.iter().any(|p| p == profile) {
                s.retired.push(profile.to_owned());
            }
        });
    }

    pub fn other_device_writes(&self, scope: &str, key: &str, value: Option<&str>) {
        let mut vault = self.vault.lock();
        let n = vault.ops.len() as u64 + 1;
        vault.ops.push(RemoteOp {
            scope: scope.to_owned(),
            key: key.to_owned(),
            value: value.map(str::to_owned),
            device: "OTHER".into(),
            n,
        });
    }

    pub fn synced_into_session(&self, profile: &str, key: &str) {
        self.user_wrote
            .lock()
            .remove(&(profile.to_owned(), key.to_owned()));
    }

    pub fn lag_explains(
        &self,
        recovered_from: usize,
        restored: &SessionState,
    ) -> BTreeSet<(String, String)> {
        self.user_wrote
            .lock()
            .iter()
            .filter(|((profile, key), (at, wrote))| {
                let then = restored.profiles.get(profile).and_then(|p| p.get(key));
                *at > recovered_from && then != wrote.as_ref()
            })
            .map(|(written, _)| written.clone())
            .collect()
    }

    pub fn live_has(&self, key: &str) -> bool {
        self.session
            .lock()
            .profiles
            .values()
            .any(|pins| pins.contains_key(key))
    }

    pub fn keychain_loses_every_key(&self) {
        self.keychain.lock().clear();
        *self.key_lost.lock() = true;
    }

    pub fn save_key(&self, device: &str, entropy: Vec<u8>) -> bool {
        if !self.outside("keychain:save") {
            return false;
        }
        self.keychain.lock().insert(device.to_owned(), entropy);
        *self.key_lost.lock() = false;
        true
    }

    pub fn violate(&self, broken: super::super::invariants::Broken) {
        if !self.recorder.is_dead() {
            self.violations.lock().push(broken);
        }
    }

    pub fn note(&self, view: View) {
        let at = self.recorder.boundaries();
        if self.recorder.is_dead() {
            return;
        }
        self.noted.lock().push(Noted { at, view });
    }

    pub fn publish(&self, scope: &str, key: &str, value: Option<&str>, device: &str) -> bool {
        if !self.outside(&format!("vault:{scope}:{key}")) {
            return false;
        }
        let mut vault = self.vault.lock();
        let n = vault.ops.len() as u64 + 1;
        vault.ops.push(RemoteOp {
            scope: scope.to_owned(),
            key: key.to_owned(),
            value: value.map(str::to_owned),
            device: device.to_owned(),
            n,
        });
        self.published.lock().push(Published {
            scope: scope.to_owned(),
            key: key.to_owned(),
            value: value.map(str::to_owned),
            after_launch: self.relaunched,
        });
        true
    }

    pub fn session_lags(&self) -> Vec<(usize, SessionState)> {
        let saves = self.session_saves.lock().clone();
        let live = self.session.lock().clone();
        let mut out = vec![(saves.len(), live)];
        let mark_moves: Vec<usize> = saves
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| pair[0].mark != pair[1].mark)
            .map(|(i, _)| i + 1)
            .collect();
        if let Some(at) = mark_moves.last().copied() {
            let before = saves[at - 1].clone();
            if !out.iter().any(|(_, s)| *s == before) {
                out.push((at, before));
            }
        }
        if let Some(first) = saves.first()
            && !out.iter().any(|(_, s)| s == first)
        {
            out.push((1, first.clone()));
        }
        out
    }

    pub fn crashed_into(&self, variant: Variant, session: SessionState) -> World {
        let (image, synced): (Image, _) = self.fs.image_with_data(variant);
        let durable: Image = self.fs.image(Variant::Durable);
        let recorder = Recorder::default();
        World {
            data_dir: self.data_dir.clone(),
            fs: Arc::new(RecordingFs::from_images(
                &self.data_dir,
                &image,
                &synced,
                &durable,
                recorder.clone(),
            )),
            recorder,
            keychain: Mutex::new(self.keychain.lock().clone()),
            session: Mutex::new(session.clone()),
            session_saves: Mutex::new(vec![session]),
            vault: Mutex::new(self.vault.lock().clone()),
            noted: Mutex::new(Vec::new()),
            user_deleted: Mutex::new(self.user_deleted.lock().clone()),
            published: Mutex::new(Vec::new()),
            relaunched: true,
            key_lost: Mutex::new(*self.key_lost.lock()),
            violations: Mutex::new(Vec::new()),
            user_wrote: Mutex::new(self.user_wrote.lock().clone()),
            ids: Mutex::new(0),
        }
    }
}

pub trait Driver {
    fn name(&self) -> &'static str;
    fn launch(&mut self, world: &World) -> Launched;
    fn turn_on(&mut self, world: &World, folder: &str);
    fn join(&mut self, world: &World, folder: &str);
    fn add_profile(&mut self, world: &World, profile: &str, sync_id: &str);
    fn cycle(&mut self, world: &World);
    fn retire_deleted(&mut self, world: &World);
    fn readd(&mut self, world: &World, sync_id: &str, profile: &str);
    fn stop(&mut self, world: &World, delete_data: bool);
    fn stop_cold(&mut self, world: &World);
    fn compact(&mut self, world: &World);
    fn quit(&mut self, world: &World);
    fn view(&self) -> Option<View>;
    fn stop_racing_save(&mut self, world: &World, delete_data: bool) {
        self.stop(world, delete_data);
    }
    fn loaded(&self) -> Option<View> {
        self.view()
    }
    fn launch_effects(&self) -> Option<usize> {
        None
    }
    fn older_build_left_its_state(&mut self, _world: &World) {}
    fn enter_phrase(&mut self, _world: &World, _folder: &str) {}
}

pub type MakeDriver = fn() -> Box<dyn Driver>;
