use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::{Map, Value};
use state::sync::{ProfileLink, SyncDoc};
use state::sync_engine::Clock;
use state::sync_engine::scope::{ScopeState, start_rebase};

use super::super::super::keys::KeyState;
use super::legacy_files::{
    DOC, DocGate, STATE, SavedRebases, Scopes, SyncFiles, open_local, profile_scope, seal_local,
    write_text, writing_doc,
};
use super::model_cycle::{
    Durable, REBASE_SCOPES, RETIRE, SCOPE_GEN, cycle_scope, doc_view, entropy_for, scope_view,
    session_mark, set_mark,
};
use super::world::{Driver, Launched, View, World};

pub struct LegacyDriver {
    files: Option<SyncFiles>,
    keys: Arc<KeyState>,
    gate: Arc<DocGate>,
    doc: SyncDoc,
    scopes: Scopes,
    marks: Arc<Mutex<Vec<String>>>,
    acks: Arc<Mutex<Vec<Vec<String>>>>,
    loaded: Option<View>,
}

impl Default for LegacyDriver {
    fn default() -> Self {
        LegacyDriver {
            files: None,
            keys: Arc::new(KeyState::default()),
            gate: Arc::new(DocGate::default()),
            doc: SyncDoc::default(),
            scopes: Scopes::new(),
            marks: Arc::new(Mutex::new(Vec::new())),
            acks: Arc::new(Mutex::new(Vec::new())),
            loaded: None,
        }
    }
}

fn rebase_scopes(doc: &SyncDoc) -> Vec<(String, String)> {
    doc.extra
        .get(REBASE_SCOPES)
        .and_then(Value::as_object)
        .map(|owed| {
            owed.iter()
                .filter_map(|(n, id)| Some((n.clone(), id.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

fn set_rebase_scopes(doc: &mut SyncDoc, owed: Vec<(String, String)>) {
    if owed.is_empty() {
        doc.extra.shift_remove(REBASE_SCOPES);
        return;
    }
    let map: Map<String, Value> = owed
        .into_iter()
        .map(|(n, id)| (n, Value::String(id)))
        .collect();
    doc.extra
        .insert(REBASE_SCOPES.to_owned(), Value::Object(map));
}

fn owe_rebase(doc: &mut SyncDoc, scopes: &mut Scopes, names: &[String], recovery: &str) {
    for name in names {
        if let Some(scoped) = scopes.get_mut(name) {
            start_rebase(scoped, Some(recovery.to_owned()));
        }
    }
    let mut owed = rebase_scopes(doc);
    for name in names {
        match owed.iter_mut().find(|(n, _)| n == name) {
            Some(entry) => entry.1 = recovery.to_owned(),
            None => owed.push((name.clone(), recovery.to_owned())),
        }
    }
    set_rebase_scopes(doc, owed);
}

fn rebase_recorded(doc: &mut SyncDoc, saved: &SavedRebases, exists: impl Fn(&str) -> bool) {
    let owed = rebase_scopes(doc);
    if owed.is_empty() {
        return;
    }
    let left = owed
        .into_iter()
        .filter(|(n, r)| exists(n) && saved.get(n).and_then(Option::as_deref) != Some(r.as_str()))
        .collect();
    set_rebase_scopes(doc, left);
}

fn settle_scope_generations(doc: &SyncDoc, scopes: &mut Scopes) -> Vec<String> {
    let mut replaced = Vec::new();
    for link in doc.profiles.values() {
        let Some(generation) = link.extra.get(SCOPE_GEN) else {
            continue;
        };
        let name = profile_scope(&link.sync_id);
        if scopes
            .get(&name)
            .is_some_and(|s| s.other.get(SCOPE_GEN) == Some(generation))
        {
            continue;
        }
        scopes.shift_remove(&name);
        let mut fresh = ScopeState {
            await_remote: Some(true),
            ..ScopeState::default()
        };
        fresh.other.insert(SCOPE_GEN.to_owned(), generation.clone());
        scopes.insert(name.clone(), fresh);
        replaced.push(name);
    }
    replaced
}

fn new_link(sync_id: &str, sgen: &str) -> ProfileLink {
    let mut link = ProfileLink {
        sync_id: sync_id.to_owned(),
        enabled: true,
        extra: Default::default(),
    };
    link.extra
        .insert(SCOPE_GEN.to_owned(), Value::String(sgen.to_owned()));
    link
}

fn scoped_with(sgen: &str) -> ScopeState {
    let mut state = ScopeState::default();
    state
        .other
        .insert(SCOPE_GEN.to_owned(), Value::String(sgen.to_owned()));
    state
}

impl LegacyDriver {
    fn files(&mut self) -> &mut SyncFiles {
        self.files.as_mut().expect("legacy files")
    }

    fn open(&mut self, world: &World) {
        let mut files = SyncFiles::new(
            &world.data_dir,
            self.keys.clone(),
            world.fs.clone(),
            self.gate.clone(),
        );
        let marks = self.marks.clone();
        files.on_mark_saved(Box::new(move |mark| marks.lock().push(mark)));
        let acks = self.acks.clone();
        files.on_acks_saved(Box::new(move |profiles| acks.lock().push(profiles)));
        self.files = Some(files);
    }

    fn drain(&mut self, world: &World) {
        for mark in std::mem::take(&mut *self.marks.lock()) {
            if world.outside("session:mark") {
                world.session_edit(|s| s.mark = mark);
            }
        }
        for profiles in std::mem::take(&mut *self.acks.lock()) {
            if world.outside("session:forget-retired") {
                world.session_edit(|s| s.retired.retain(|p| !profiles.contains(p)));
            }
        }
    }

    fn noted(&self, world: &World) {
        if let Some(view) = self.view() {
            world.note(view);
        }
    }

    fn save(&mut self, world: &World) {
        let doc = self.doc.clone();
        let saved = {
            let LegacyDriver { files, scopes, .. } = self;
            files.as_mut().expect("files").save(&doc, scopes, None)
        };
        if let Some(saved) = saved {
            let scopes = &self.scopes;
            rebase_recorded(&mut self.doc, &saved, |n| scopes.contains_key(n));
        }
        self.drain(world);
        self.noted(world);
    }

    fn moved(&mut self, world: &World, writes: u64) {
        if writes > 0 {
            let mark = world.id("sm");
            set_mark(&mut self.doc, &mark);
            self.files().owe_store_mark(mark);
        }
    }

    fn settle_launch_mark(&mut self, world: &World) -> bool {
        let session = world.session.lock().clone();
        let mut owed = false;
        for id in &session.retired {
            if session.profiles.contains_key(id) {
                continue;
            }
            if let Some(link) = self.doc.profiles.get_mut(id)
                && link.extra.get(RETIRE) != Some(&Value::Bool(true))
            {
                link.extra.insert(RETIRE.to_owned(), Value::Bool(true));
                owed = true;
            }
        }
        let unmarked = session_mark(&self.doc).is_none();
        let stale = if unmarked {
            self.scopes.values().any(|s| !s.base.is_empty())
        } else {
            session_mark(&self.doc) != Some(session.mark.as_str())
        };
        if stale {
            let names: Vec<String> = self.scopes.keys().cloned().collect();
            let recovery = world.id("rb");
            owe_rebase(&mut self.doc, &mut self.scopes, &names, &recovery);
            if unmarked {
                set_mark(&mut self.doc, &world.id("sm"));
            }
            owed = true;
        } else if unmarked {
            set_mark(&mut self.doc, &session.mark);
            let mark = session.mark.clone();
            self.files().owe_store_mark(mark);
            owed = true;
        }
        for (name, recovery) in rebase_scopes(&self.doc) {
            if let Some(scoped) = self.scopes.get_mut(&name)
                && scoped.rebase_id.as_deref() != Some(recovery.as_str())
            {
                start_rebase(scoped, Some(recovery));
            }
        }
        owed
    }

    fn sync_one(&mut self, world: &World, scope: &str, profile: &str) -> bool {
        let mut state = self.scopes.shift_remove(scope).unwrap_or_default();
        state.track_touched();
        let me = self.doc.device_id.clone().unwrap_or_default();
        let mut marked = 0;
        let mut failed = false;
        let out = {
            let driver = &mut *self;
            let mut persist = |durable: Durable<'_>| {
                let Durable::Outgoing(live, file, writes) = durable;
                if writes > marked {
                    driver.moved(world, writes - marked);
                    marked = writes;
                }
                let doc = driver.doc.clone();
                let written = live.written_seq();
                let LegacyDriver { files, scopes, .. } = driver;
                let files = files.as_mut().expect("files");
                let landed = files
                    .save_mark(&doc, scopes, Some((scope, written)))
                    .and_then(|_| files.persist_journal(scope, std::slice::from_ref(file)));
                driver.drain(world);
                failed |= landed.is_err();
                landed.is_ok()
            };
            cycle_scope(world, profile, scope, &mut state, &me, &mut persist)
        };
        if out.aborted || failed {
            self.scopes.insert(scope.to_owned(), state);
            return false;
        }
        if out.session_writes > marked {
            self.moved(world, out.session_writes - marked);
        }
        let doc = self.doc.clone();
        let device = doc.device_id.clone();
        let clock = Clock::new(device.as_deref().unwrap_or_default(), None);
        let journalled = {
            let LegacyDriver { files, scopes, .. } = &mut *self;
            let files = files.as_mut().expect("files");
            let marked = files.save_mark(&doc, scopes, Some((scope, state.written_seq())));
            files.journal_scope_changes(scope, &mut state, device.as_deref(), &clock, marked)
        };
        self.drain(world);
        if journalled {
            let saved: SavedRebases =
                std::iter::once((scope.to_owned(), state.rebase_id.clone())).collect();
            let scopes = &self.scopes;
            rebase_recorded(&mut self.doc, &saved, |n| {
                n == scope || scopes.contains_key(n)
            });
        }
        self.scopes.insert(scope.to_owned(), state);
        self.noted(world);
        true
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
        self.keys.set(Some(&entropy));
        let mut fresh = SyncDoc {
            types: self.doc.types.clone(),
            enabled: true,
            folder: Some(folder.to_owned()),
            device_id: Some(device),
            ..SyncDoc::default()
        };
        let here = world.session.lock().mark.clone();
        set_mark(&mut fresh, &here);
        self.files().owe_store_mark(here);
        if self.files().start_over(&fresh, &Scopes::new()).is_err() {
            return;
        }
        self.drain(world);
        self.doc = fresh;
        self.scopes.clear();
        self.noted(world);
    }

    fn stop_with(&mut self, world: &World, delete_data: bool, racing: bool) {
        let before = self.doc.clone();
        let fresh = SyncDoc {
            folder: before.folder.clone(),
            types: before.types.clone(),
            ..SyncDoc::default()
        };
        if self.files().save_doc_now(&fresh, &Scopes::new()).is_err() {
            return;
        }
        self.drain(world);
        if racing {
            let LegacyDriver {
                files, scopes, doc, ..
            } = &mut *self;
            files.as_mut().expect("files").save(doc, scopes, None);
            self.drain(world);
        }
        if delete_data && let Some(folder) = &before.folder {
            if !world.outside("vault:delete-chain") {
                return;
            }
            world.vault.lock().chains.remove(folder);
        }
        if let Some(device) = &before.device_id {
            if !world.outside("keychain:delete") {
                return;
            }
            world.keychain.lock().remove(device);
            self.keys.set(None);
        }
        self.doc = fresh.clone();
        self.scopes.clear();
        let _ = self.files().start_over(&fresh, &Scopes::new());
        self.drain(world);
        self.noted(world);
    }
}

impl Driver for LegacyDriver {
    fn name(&self) -> &'static str {
        "legacy"
    }

    fn launch(&mut self, world: &World) -> Launched {
        self.open(world);
        self.doc = self.files().read_doc().unwrap_or_default();
        let enabled = self.doc.enabled;
        let Some(device) = self.doc.device_id.clone().filter(|_| enabled) else {
            self.loaded = self.view();
            self.noted(world);
            let retired = world.session.lock().retired.clone();
            if !retired.is_empty() && world.outside("session:forget-retired") {
                world.session_edit(|s| s.retired.clear());
            }
            return Launched::Off;
        };
        let Some(entropy) = world.keychain.lock().get(&device).cloned() else {
            self.loaded = self.view();
            self.noted(world);
            return Launched::Locked;
        };
        self.keys.set(Some(&entropy));
        let mut doc = self.doc.clone();
        self.scopes = self.files().load_state(&mut doc);
        self.doc = doc;
        self.loaded = self.view();
        self.noted(world);
        let replaced = settle_scope_generations(&self.doc, &mut self.scopes);
        for scope in replaced {
            self.files().note_replaced(&scope);
        }
        if self.settle_launch_mark(world) {
            self.files().owe_mark();
            let doc = self.doc.clone();
            let LegacyDriver { files, scopes, .. } = &mut *self;
            let _ = files.as_mut().expect("files").save_mark(&doc, scopes, None);
            self.drain(world);
        }
        self.noted(world);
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
        self.doc
            .profiles
            .insert(profile.to_owned(), new_link(sync_id, &sgen));
        self.scopes
            .insert(profile_scope(sync_id), scoped_with(&sgen));
        self.save(world);
    }

    fn cycle(&mut self, world: &World) {
        if !self.doc.enabled || self.keys.keys().is_none() {
            return;
        }
        self.retire_deleted(world);
        let session = world.session.lock().clone();
        let links: Vec<(String, ProfileLink)> = self
            .doc
            .profiles
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (profile_id, link) in links {
            let exists = session.profiles.contains_key(&profile_id);
            let retire = link.extra.get(RETIRE) == Some(&Value::Bool(true));
            let scope = profile_scope(&link.sync_id);
            if retire {
                if let Some(l) = self.doc.profiles.get_mut(&profile_id) {
                    l.extra.shift_remove(RETIRE);
                }
                if !exists {
                    self.doc.profiles.shift_remove(&profile_id);
                    self.scopes.shift_remove(&scope);
                }
                continue;
            }
            if !exists || !link.enabled {
                continue;
            }
            if !self.sync_one(world, &scope, &profile_id) {
                return;
            }
        }
        self.save(world);
    }

    fn retire_deleted(&mut self, world: &World) {
        let session = world.session.lock().clone();
        let mut unlinked = Vec::new();
        for id in &session.retired {
            let here = session.profiles.contains_key(id);
            match self.doc.profiles.get_mut(id) {
                _ if here => {
                    if world.outside("session:forget-retired") {
                        let id = id.clone();
                        world.session_edit(|s| s.retired.retain(|p| *p != id));
                    }
                }
                None => unlinked.push(id.clone()),
                Some(link) => {
                    link.extra.insert(RETIRE.to_owned(), Value::Bool(true));
                }
            }
        }
        self.files().owe_acks(unlinked);
    }

    fn readd(&mut self, world: &World, sync_id: &str, profile: &str) {
        if !world.outside("session:create-profile") {
            return;
        }
        world.user_creates_profile(profile);
        let sgen = world.id("sg");
        self.doc.profiles.retain(|_, l| l.sync_id != sync_id);
        self.doc
            .profiles
            .insert(profile.to_owned(), new_link(sync_id, &sgen));
        let name = profile_scope(sync_id);
        let had_one = self.scopes.shift_remove(&name).is_some();
        let mut fresh = scoped_with(&sgen);
        fresh.await_remote = Some(true);
        self.scopes.insert(name.clone(), fresh);
        if had_one {
            let recovery = world.id("rb");
            owe_rebase(
                &mut self.doc,
                &mut self.scopes,
                std::slice::from_ref(&name),
                &recovery,
            );
        }
        self.files().note_replaced(&name);
        self.files().owe_mark();
        self.save(world);
    }

    fn stop(&mut self, world: &World, delete_data: bool) {
        self.stop_with(world, delete_data, false);
    }

    fn stop_racing_save(&mut self, world: &World, delete_data: bool) {
        self.stop_with(world, delete_data, true);
    }

    fn stop_cold(&mut self, world: &World) {
        let gate = self.gate.clone();
        let fs = world.fs.clone();
        let dir = world.data_dir.clone();
        let mut doc = SyncFiles::new(
            &dir,
            Arc::new(KeyState::default()),
            fs.clone(),
            gate.clone(),
        )
        .read_doc()
        .unwrap_or_default();
        writing_doc(&gate, true, || {
            if let Some(device) = doc.device_id.clone() {
                if !world.outside("keychain:delete") {
                    return;
                }
                world.keychain.lock().remove(&device);
            }
            doc = SyncDoc {
                folder: doc.folder.take(),
                types: std::mem::take(&mut doc.types),
                ..SyncDoc::default()
            };
            let json = state::sync_engine::js_json(&doc.to_value());
            let _ = write_text(fs.as_ref(), &dir, DOC, &json);
        });
        self.doc = doc;
        self.scopes.clear();
        self.noted(world);
    }

    fn compact(&mut self, world: &World) {
        let doc = self.doc.clone();
        let saved = {
            let LegacyDriver { files, scopes, .. } = &mut *self;
            files
                .as_mut()
                .expect("files")
                .checkpoint(&doc, scopes, None)
        };
        if let Some(saved) = saved {
            let scopes = &self.scopes;
            rebase_recorded(&mut self.doc, &saved, |n| scopes.contains_key(n));
        }
        self.drain(world);
        self.noted(world);
    }

    fn quit(&mut self, world: &World) {
        if self.files.is_some() && self.doc.enabled {
            self.compact(world);
        }
    }

    fn view(&self) -> Option<View> {
        let mut view = doc_view(&self.doc, self.doc.device_id.clone());
        let owed: Vec<String> = rebase_scopes(&self.doc)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        view.scopes = self
            .scopes
            .iter()
            .map(|(name, state)| {
                let sgen = state
                    .other
                    .get(SCOPE_GEN)
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let mut scoped = scope_view(state, sgen);
                scoped.rebasing |= owed.contains(name);
                (name.clone(), scoped)
            })
            .collect();
        view.mark = session_mark(&self.doc).map(str::to_owned);
        Some(view)
    }

    fn loaded(&self) -> Option<View> {
        self.loaded.clone()
    }

    fn enter_phrase(&mut self, world: &World, folder: &str) {
        let Some(device) = self.doc.device_id.clone().filter(|_| self.doc.enabled) else {
            return;
        };
        if !world.save_key(&device, entropy_for(folder)) {
            return;
        }
        self.launch(world);
    }

    fn older_build_left_its_state(&mut self, world: &World) {
        let Some(keys) = self.keys.keys() else { return };
        let path = world.data_dir.join(STATE);
        let Some(sealed) = world
            .fs
            .live_file(&path)
            .and_then(|b| String::from_utf8(b).ok())
        else {
            return;
        };
        let Some(text) = open_local(&keys, &self.keys, &sealed) else {
            return;
        };
        let Ok(Value::Object(mut map)) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        map.shift_remove("device");
        let Some(resealed) = seal_local(&keys, &state::sync_engine::js_json(&Value::Object(map)))
        else {
            return;
        };
        let _ = write_text(world.fs.as_ref(), &world.data_dir, STATE, &resealed);
        let off = SyncDoc {
            folder: self.doc.folder.clone(),
            types: self.doc.types.clone(),
            ..SyncDoc::default()
        };
        let json = state::sync_engine::js_json(&off.to_value());
        let _ = write_text(world.fs.as_ref(), &world.data_dir, DOC, &json);
        if let Some(device) = &self.doc.device_id {
            world.keychain.lock().remove(device);
        }
        self.doc = off;
        self.scopes.clear();
        self.keys.set(None);
    }
}
