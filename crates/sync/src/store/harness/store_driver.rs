use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;
use state::sync::{ProfileLink, SyncDoc};
use state::sync_engine::scope::{ScopeState, start_rebase};
use state::sync_engine::sync_core::SyncKeys;

use super::super::effects::{EffectOutcome, Outside};
use super::super::invariants::Broken;
use super::super::model::{CommitError, Effect, Entry, Generation, HeadId, OpenError, Scopes, Txn};
use super::super::writer::SyncStore;
use super::model_cycle::{
    ADDING, Durable, RETIRE, SCOPE_GEN, cycle_scope, doc_view, entropy_for, scope_of, scope_view,
    session_mark, set_mark,
};
use super::world::{Driver, Launched, View, World};

pub struct WorldOutside<'a> {
    pub world: &'a World,
}

impl Outside for WorldOutside<'_> {
    fn quitting(&self) -> bool {
        false
    }

    fn run(&self, effect: &Effect, _at_launch: bool) -> EffectOutcome {
        let world = self.world;
        let done = match effect {
            Effect::StoreMark { mark } => {
                world.outside("session:mark") && {
                    world.session_edit(|s| s.mark = mark.clone());
                    true
                }
            }
            Effect::ForgetRetired { profiles } => {
                world.outside("session:forget-retired") && {
                    world.session_edit(|s| s.retired.retain(|p| !profiles.contains(p)));
                    true
                }
            }
            Effect::CreateProfile { profile, .. } => {
                let session = world.session.lock().clone();
                if session.profiles.contains_key(profile) || session.retired.contains(profile) {
                    true
                } else {
                    world.outside("session:create-profile") && {
                        world.user_creates_profile(profile);
                        true
                    }
                }
            }
            Effect::DeleteChain { folder, .. } => {
                world.outside("vault:delete-chain") && {
                    world.vault.lock().chains.remove(folder);
                    true
                }
            }
            Effect::ForgetDrive { .. } => true,
            Effect::ForgetKey { device } => {
                world.outside("keychain:delete") && {
                    world.keychain.lock().remove(device);
                    true
                }
            }
        };
        if done {
            EffectOutcome::Done
        } else {
            EffectOutcome::Later
        }
    }
}

#[derive(Default)]
pub struct StoreDriver {
    pub marks_again_at_launch: bool,
    pub migrate_on_launch: bool,
    store: Option<SyncStore>,
    loaded: Option<View>,
    pub launch_effects: usize,
    pub stale_refused: u64,
}

pub fn store_view(store: &SyncStore) -> View {
    let head = store.head();
    let mut view = doc_view(&head.doc, head.setup.clone());
    view.device = head.device.clone().or(view.device);
    view.scopes = head
        .scopes
        .iter()
        .map(|(name, state)| {
            (
                name.clone(),
                scope_view(state, head.sgens.get(name).cloned()),
            )
        })
        .collect();
    view
}

pub fn judged(
    world: &World,
    store: &SyncStore,
    done: Result<HeadId, CommitError>,
) -> Result<HeadId, CommitError> {
    if done.is_ok() && !store.synced() {
        world.violate(Broken::new(
            10,
            "a step reported success while a flush it depends on was still pending",
        ));
    }
    done
}

pub fn head_moved(done: &Result<HeadId, CommitError>) -> bool {
    matches!(done, Ok(_) | Err(CommitError::Unsynced(_)))
}

fn link(sync_id: &str, sgen: &str) -> ProfileLink {
    let mut link = ProfileLink {
        sync_id: sync_id.to_owned(),
        enabled: true,
        extra: Default::default(),
    };
    link.extra
        .insert(SCOPE_GEN.to_owned(), Value::String(sgen.to_owned()));
    link
}

impl StoreDriver {
    pub fn store(&mut self) -> Option<&mut SyncStore> {
        self.store.as_mut()
    }

    fn base(&self) -> Option<HeadId> {
        self.store.as_ref().map(|s| s.head().id)
    }

    fn landed(&mut self, world: &World) {
        let Some(store) = self.store.as_mut() else {
            return;
        };
        world.note(store_view(store));
        let outside = WorldOutside { world };
        store.run_effects(&outside, false);
        if store.flush_acks().is_ok_and(|id| id.is_some()) {
            world.note(store_view(store));
        }
    }

    fn commit(&mut self, world: &World, txn: Txn) -> Result<HeadId, CommitError> {
        let base = self.base().ok_or(CommitError::Closed)?;
        let store = self.store.as_mut().ok_or(CommitError::Closed)?;
        let done = store.commit(base, txn);
        let done = judged(world, store, done);
        if head_moved(&done) {
            self.landed(world);
        }
        done
    }

    fn setup(&self) -> Option<String> {
        self.store.as_ref().and_then(|s| s.head().setup.clone())
    }

    fn doc(&self) -> SyncDoc {
        self.store
            .as_ref()
            .map(|s| (*s.head().doc).clone())
            .unwrap_or_default()
    }

    fn reconcile(&mut self, world: &World) {
        let session = world.session.lock().clone();
        let mut doc = self.doc();
        let mut effects = Vec::new();
        let mut changed = false;
        let mut forget = Vec::new();
        for profile in &session.retired {
            let here = session.profiles.contains_key(profile);
            match doc.profiles.get_mut(profile) {
                Some(_) if here => forget.push(profile.clone()),
                None => forget.push(profile.clone()),
                Some(link) => {
                    if link.extra.get(RETIRE) != Some(&Value::Bool(true)) {
                        link.extra.insert(RETIRE.to_owned(), Value::Bool(true));
                        changed = true;
                    }
                }
            }
        }
        if !forget.is_empty() {
            effects.push(Effect::ForgetRetired { profiles: forget });
        }
        for (profile, link) in doc.profiles.iter_mut() {
            if link.extra.get(ADDING) == Some(&Value::Bool(true))
                && session.profiles.contains_key(profile)
            {
                link.extra.shift_remove(ADDING);
                changed = true;
            }
        }
        let head_scopes = self
            .store
            .as_ref()
            .map(|s| s.head().scopes.clone())
            .unwrap_or_default();
        let unmarked = session_mark(&doc).is_none();
        let stale = if unmarked {
            head_scopes.values().any(|s| !s.base.is_empty())
        } else {
            session_mark(&doc) != Some(session.mark.as_str())
        };
        let mut entries = Vec::new();
        if stale {
            let recovery = world.id("rb");
            let sgens = self
                .store
                .as_ref()
                .map(|s| s.head().sgens.clone())
                .unwrap_or_default();
            for (name, state) in head_scopes.iter() {
                let mut state = state.clone();
                start_rebase(&mut state, Some(recovery.clone()));
                if let Some(sgen) = sgens.get(name) {
                    entries.push(Entry::reset(name, sgen, &state));
                }
            }
            if unmarked {
                set_mark(&mut doc, &world.id("sm"));
            }
            changed = true;
        } else if unmarked {
            set_mark(&mut doc, &session.mark);
            changed = true;
        }
        if changed || !effects.is_empty() || !entries.is_empty() {
            let _ = self.commit(
                world,
                Txn {
                    setup: self.setup(),
                    doc: changed.then_some(doc),
                    entries,
                    effects,
                    ..Txn::default()
                },
            );
        }
    }

    fn cycle_one(&mut self, world: &World, profile: &str, sync_id: &str) -> bool {
        let Some(store) = self.store.as_ref() else {
            return false;
        };
        let scope = scope_of(sync_id);
        let head = store.head();
        let Some(sgen) = head.sgens.get(&scope).cloned() else {
            return true;
        };
        let mut state: ScopeState = head.scopes.get(&scope).cloned().unwrap_or_default();
        let before_rest = state.rest_value();
        let me = head.device.clone().unwrap_or_default();
        let setup = head.setup.clone();
        state.track_touched();
        let mut marked = 0;
        let mut failed = false;
        let out = {
            let driver = &mut *self;
            let mut persist = |durable: Durable<'_>| {
                let Durable::Outgoing(_, file, writes) = durable;
                let mut doc = driver.doc();
                let mut effects = Vec::new();
                if writes > marked {
                    let mark = world.id("sm");
                    set_mark(&mut doc, &mark);
                    effects.push(Effect::StoreMark { mark });
                    marked = writes;
                }
                let done = driver.commit(
                    world,
                    Txn {
                        setup: setup.clone(),
                        doc: (!effects.is_empty()).then_some(doc),
                        entries: vec![Entry::Outgoing {
                            scope: scope.clone(),
                            sgen: sgen.clone(),
                            files: vec![file.clone()],
                        }],
                        effects,
                        ..Txn::default()
                    },
                );
                failed |= !head_moved(&done);
                head_moved(&done)
            };
            cycle_scope(world, profile, &scope, &mut state, &me, &mut persist)
        };
        if out.aborted || failed {
            return false;
        }
        let (records, base) = state.take_touched();
        let store = self.store.as_mut().expect("store");
        store.owe(&scope, records, base);
        let token = store.owed(&scope);
        if token.records.is_empty() && token.base.is_empty() && state.rest_value() == before_rest {
            return true;
        }
        let mut doc = self.doc();
        let mut effects = Vec::new();
        if out.session_writes > marked {
            let mark = world.id("sm");
            set_mark(&mut doc, &mark);
            effects.push(Effect::StoreMark { mark });
        }
        let done = self.commit(
            world,
            Txn {
                setup,
                doc: (!effects.is_empty()).then_some(doc),
                entries: vec![Entry::delta(&scope, &sgen, &state, &token)],
                effects,
                owed: vec![token],
                ..Txn::default()
            },
        );
        head_moved(&done)
    }

    fn begin(&mut self, world: &World, folder: &str) {
        let device = world.id("DEV");
        let entropy = entropy_for(folder);
        if !world.outside("keychain:save") {
            return;
        }
        world
            .keychain
            .lock()
            .insert(device.clone(), entropy.clone());
        let keys = Arc::new(SyncKeys::new(&entropy));
        let mut doc = SyncDoc {
            enabled: true,
            folder: Some(folder.to_owned()),
            device_id: Some(device.clone()),
            types: self.doc().types,
            ..SyncDoc::default()
        };
        set_mark(&mut doc, &world.session.lock().mark.clone());
        let Some(base) = self.base() else { return };
        let setup = world.id("su");
        let store = self.store.as_mut().expect("store");
        let began = store.begin_setup(base, setup, device, doc, keys);
        if head_moved(&judged(world, store, began)) {
            self.landed(world);
        }
    }
}

impl Driver for StoreDriver {
    fn name(&self) -> &'static str {
        "store"
    }

    fn launch(&mut self, world: &World) -> Launched {
        let opened = if self.migrate_on_launch {
            let key_for = |device: &str| {
                world
                    .keychain
                    .lock()
                    .get(device)
                    .map(|entropy| Arc::new(SyncKeys::new(entropy)))
            };
            super::super::migrate::open(&world.data_dir, world.fs.clone(), &key_for).and_then(
                |handle| {
                    Arc::try_unwrap(handle)
                        .map(parking_lot::Mutex::into_inner)
                        .map_err(|_| OpenError::Busy)
                },
            )
        } else {
            SyncStore::open(&world.data_dir, world.fs.clone())
        };
        let mut store = match opened {
            Ok(store) => store,
            Err(OpenError::Damaged(problem)) => return Launched::Paused(problem),
            Err(problem) => return Launched::Paused(problem.to_string()),
        };
        if !store.initialized() {
            let installed = store.install(Generation {
                setup: None,
                device: None,
                doc: SyncDoc::default(),
                scopes: Scopes::new(),
                sgens: BTreeMap::new(),
                clock: None,
                effects: Vec::new(),
                carry_effects: false,
                keys: None,
            });
            if installed.is_err() {
                return Launched::Paused("the first generation couldn't be written".into());
            }
        }
        let device = store.head().device.clone();
        let key = device
            .as_ref()
            .and_then(|d| world.keychain.lock().get(d).cloned());
        if let Some(entropy) = key {
            let _ = store.unlock(Arc::new(SyncKeys::new(&entropy)));
        }
        self.loaded = Some(store_view(&store));
        world.note(store_view(&store));
        let outside = WorldOutside { world };
        if self.marks_again_at_launch {
            for listed in store.head().effects.iter() {
                if matches!(listed.effect, Effect::StoreMark { .. }) {
                    outside.run(&listed.effect, true);
                }
            }
        }
        self.launch_effects = store.run_effects(&outside, true);
        let _ = store.flush_acks();
        let locked = store.head().locked;
        let enabled = store.head().enabled();
        self.store = Some(store);
        if locked {
            return Launched::Locked;
        }
        if !enabled {
            return Launched::Off;
        }
        self.reconcile(world);
        Launched::Ready
    }

    fn turn_on(&mut self, world: &World, folder: &str) {
        if !world.outside("vault:create-chain") {
            return;
        }
        world.vault.lock().chains.insert(folder.to_owned());
        self.begin(world, folder);
    }

    fn join(&mut self, world: &World, folder: &str) {
        self.begin(world, folder);
    }

    fn add_profile(&mut self, world: &World, profile: &str, sync_id: &str) {
        let sgen = world.id("sg");
        let mut doc = self.doc();
        doc.profiles
            .insert(profile.to_owned(), link(sync_id, &sgen));
        let _ = self.commit(
            world,
            Txn {
                setup: self.setup(),
                doc: Some(doc),
                entries: vec![Entry::reset(
                    &scope_of(sync_id),
                    &sgen,
                    &ScopeState::default(),
                )],
                ..Txn::default()
            },
        );
    }

    fn cycle(&mut self, world: &World) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        if !store.head().enabled() || store.head().locked {
            return;
        }
        self.retire_deleted(world);
        let links: Vec<(String, ProfileLink)> = self
            .doc()
            .profiles
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let session = world.session.lock().clone();
        for (profile, link) in links {
            if !link.enabled
                || link.extra.get(ADDING) == Some(&Value::Bool(true))
                || !session.profiles.contains_key(&profile)
            {
                continue;
            }
            if !self.cycle_one(world, &profile, &link.sync_id) {
                return;
            }
        }
    }

    fn retire_deleted(&mut self, world: &World) {
        let session = world.session.lock().clone();
        let mut doc = self.doc();
        let mut entries = Vec::new();
        let mut forget = Vec::new();
        for profile in &session.retired {
            if session.profiles.contains_key(profile) {
                forget.push(profile.clone());
                continue;
            }
            match doc.profiles.shift_remove(profile) {
                Some(link) => {
                    let scope = scope_of(&link.sync_id);
                    if self
                        .store
                        .as_ref()
                        .is_some_and(|s| s.head().scopes.contains_key(&scope))
                    {
                        entries.push(Entry::Drop { scope });
                    }
                    forget.push(profile.clone());
                }
                None => forget.push(profile.clone()),
            }
        }
        if forget.is_empty() {
            return;
        }
        let _ = self.commit(
            world,
            Txn {
                setup: self.setup(),
                doc: Some(doc),
                entries,
                effects: vec![Effect::ForgetRetired { profiles: forget }],
                ..Txn::default()
            },
        );
    }

    fn readd(&mut self, world: &World, sync_id: &str, profile: &str) {
        let sgen = world.id("sg");
        let mut doc = self.doc();
        let mut link = link(sync_id, &sgen);
        link.extra.insert(ADDING.to_owned(), Value::Bool(true));
        doc.profiles.retain(|_, l| l.sync_id != sync_id);
        doc.profiles.insert(profile.to_owned(), link);
        let mut fresh = ScopeState::default();
        start_rebase(&mut fresh, Some(world.id("rb")));
        let added = self.commit(
            world,
            Txn {
                setup: self.setup(),
                doc: Some(doc),
                entries: vec![Entry::reset(&scope_of(sync_id), &sgen, &fresh)],
                effects: vec![Effect::CreateProfile {
                    profile: profile.to_owned(),
                    sync_id: sync_id.to_owned(),
                    details: Value::Null,
                }],
                ..Txn::default()
            },
        );
        if !head_moved(&added) || !world.session.lock().profiles.contains_key(profile) {
            return;
        }
        let mut doc = self.doc();
        if let Some(link) = doc.profiles.get_mut(profile) {
            link.extra.shift_remove(ADDING);
        }
        let _ = self.commit(
            world,
            Txn {
                doc: Some(doc),
                ..Txn::default()
            },
        );
    }

    fn stop(&mut self, world: &World, delete_data: bool) {
        self.stop_racing(world, delete_data, false);
    }

    fn stop_racing_save(&mut self, world: &World, delete_data: bool) {
        self.stop_racing(world, delete_data, true);
    }

    fn stop_cold(&mut self, world: &World) {
        self.store = None;
        let Ok(store) = SyncStore::open(&world.data_dir, world.fs.clone()) else {
            return;
        };
        self.store = Some(store);
        let doc = SyncDoc {
            folder: self.doc().folder,
            types: self.doc().types,
            ..SyncDoc::default()
        };
        let Some(base) = self.base() else { return };
        let store = self.store.as_mut().expect("store");
        let stopped = store.stop(base, doc, None);
        if head_moved(&judged(world, store, stopped)) {
            self.landed(world);
        }
    }

    fn compact(&mut self, world: &World) {
        let Some(base) = self.base() else { return };
        let store = self.store.as_mut().expect("store");
        let compacted = store.compact(base);
        if head_moved(&judged(world, store, compacted)) {
            self.landed(world);
        }
    }

    fn quit(&mut self, world: &World) {
        if let Some(store) = self.store.as_mut() {
            if store.flush_acks().is_ok_and(|id| id.is_some()) {
                world.note(store_view(store));
            }
            store.close();
        }
    }

    fn view(&self) -> Option<View> {
        self.store.as_ref().map(store_view)
    }

    fn enter_phrase(&mut self, world: &World, folder: &str) {
        let Some(store) = self.store.as_mut() else {
            return;
        };
        let Some(device) = store.head().device.clone() else {
            return;
        };
        let entropy = entropy_for(folder);
        if !world.save_key(&device, entropy.clone()) {
            return;
        }
        if store.unlock(Arc::new(SyncKeys::new(&entropy))).is_err() {
            return;
        }
        world.note(store_view(store));
        self.reconcile(world);
    }

    fn older_build_left_its_state(&mut self, world: &World) {
        self.stop(world, false);
    }

    fn loaded(&self) -> Option<View> {
        self.loaded.clone()
    }

    fn launch_effects(&self) -> Option<usize> {
        Some(self.launch_effects)
    }
}

impl StoreDriver {
    fn stop_racing(&mut self, world: &World, delete_data: bool, racing: bool) {
        let Some(base) = self.base() else { return };
        let before = self.doc();
        let doc = SyncDoc {
            folder: before.folder.clone(),
            types: before.types.clone(),
            ..SyncDoc::default()
        };
        let folder = before.folder.clone().filter(|_| delete_data);
        let store = self.store.as_mut().expect("store");
        let stopped = store.stop(base, doc, folder);
        if !head_moved(&judged(world, store, stopped)) {
            return;
        }
        if racing {
            let late = store.commit(
                base,
                Txn {
                    doc: Some(before),
                    ..Txn::default()
                },
            );
            if late == Err(CommitError::Stale) {
                self.stale_refused += 1;
            }
        }
        self.landed(world);
    }
}
