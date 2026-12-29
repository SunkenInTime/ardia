use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use serde_json::{Map, Value, json};
use state::sync::SyncDoc;
use state::sync_engine::scope::{LogFile, ScopeState};
use state::sync_engine::sync_core::SyncKeys;
use state::sync_engine::{Clock, js_json, restore_journal};
use state::sync_engine::{IndexMap, apply_batches};

use super::super::super::keys::KeyState;
use super::super::durable::{Durable, write_atomic};

pub const DOC: &str = "sync.json";
pub const STATE: &str = "sync-state.nns";
pub const JOURNAL: &str = "sync-journal.nns";
pub const APP_SCOPE: &str = "app";
const LOCAL_FILE_ID: &str = "state";
const CHECKPOINT_VERSION: u64 = 1;
const PART_VERSION: u64 = 1;
const STATE_EVERY_MS: i64 = 60 * 60_000;
const JOURNAL_BYTES_LIMIT: u64 = 1_000_000;
const JOURNAL_PARTS_LIMIT: usize = 400;
const DOC_IDLE_MS: i64 = 5 * 60_000;
const APPLYING_HOLD_MS: i64 = 2 * 60_000;

pub fn profile_scope(sync_id: &str) -> String {
    format!("p:{sync_id}")
}

pub fn journal_part(n: usize) -> String {
    format!("sync-journal-{n}.nns")
}

pub type Scopes = IndexMap<String, ScopeState>;

pub fn seal_local(keys: &SyncKeys, text: &str) -> Option<String> {
    keys.seal_local(text.as_bytes(), LOCAL_FILE_ID)
        .ok()
        .map(|sealed| base64::engine::general_purpose::STANDARD.encode(sealed))
}

pub fn open_local(keys: &SyncKeys, held: &KeyState, sealed: &str) -> Option<String> {
    let data = base64::engine::general_purpose::STANDARD
        .decode(sealed.trim())
        .ok()?;
    let plain = keys.open_local(&data, LOCAL_FILE_ID).ok()?;
    match super::super::super::vault::hide_legacy_passwords(&plain, keys) {
        Some(json) => Some(json),
        None => {
            held.mark_local_unreadable();
            None
        }
    }
}

fn read_text(fs: &dyn Durable, dir: &Path, name: &str) -> Option<String> {
    fs.read(&dir.join(name))
        .ok()
        .flatten()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .filter(|t| !t.is_empty())
}

pub fn write_text(fs: &dyn Durable, dir: &Path, name: &str, text: &str) -> std::io::Result<()> {
    write_atomic(fs, dir, name, text.as_bytes())
}

fn versioned(mut fields: Map<String, Value>, field: &str, version: u64) -> String {
    fields.insert(field.to_owned(), version.into());
    js_json(&Value::Object(fields))
}

fn upgraded(value: Value, field: &str, version: u64) -> Option<Map<String, Value>> {
    let Value::Object(map) = value else {
        return None;
    };
    let at = match map.get(field) {
        None => 0,
        Some(v) => v.as_u64()?,
    };
    (at <= version).then_some(map)
}

#[derive(Default)]
struct JournalParts {
    batches: BTreeMap<String, Vec<LogFile>>,
    parts: Option<usize>,
    bytes: u64,
    legacy: bool,
    last_id: i64,
}

#[derive(Default)]
struct StateFile {
    json: String,
    on_disk: bool,
    loaded: bool,
    saved_at: i64,
    wanted: bool,
}

#[derive(Default)]
struct DocFile {
    json: String,
    lasting: String,
    saved_at: i64,
}

pub struct SyncFiles {
    dir: PathBuf,
    keys: Arc<KeyState>,
    doc_file: DocFile,
    journal: JournalParts,
    state: StateFile,
    written_rest: HashMap<String, String>,
    holding_applying: bool,
    held_since: Option<i64>,
    mark_owed: bool,
    store_due: Option<String>,
    mark_saved: Option<MarkSaved>,
    acks_due: Vec<String>,
    acks_saved: Option<AcksSaved>,
    replaced: HashSet<String>,
    unsaved_touched: HashMap<String, (HashSet<String>, HashSet<String>)>,
    gate: Arc<DocGate>,
    fs: Arc<dyn Durable>,
}

pub type MarkSaved = Box<dyn Fn(String) + Send>;
pub type AcksSaved = Box<dyn Fn(Vec<String>) + Send>;

#[derive(Default)]
pub struct DocGate {
    closed: parking_lot::Mutex<bool>,
}

pub fn writing_doc<R>(gate: &DocGate, close: bool, write: impl FnOnce() -> R) -> R {
    let mut closed = gate.closed.lock();
    let out = write();
    *closed |= close;
    out
}

pub type SavedRebases = BTreeMap<String, Option<String>>;

pub fn doc_meta_value(doc: &SyncDoc, scopes: &Scopes, keep_synced_at: bool) -> Map<String, Value> {
    let mut value = match doc.to_value() {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    value.shift_remove("v");
    if !keep_synced_at {
        value.insert("lastSyncedAt".into(), Value::Null);
    }
    let seqs: Map<String, Value> = scopes
        .iter()
        .map(|(k, s)| (k.clone(), Value::from(s.written_seq())))
        .collect();
    value.insert("seqs".into(), Value::Object(seqs));
    value
}

impl SyncFiles {
    pub fn new(dir: &Path, keys: Arc<KeyState>, fs: Arc<dyn Durable>, gate: Arc<DocGate>) -> Self {
        SyncFiles {
            dir: dir.to_path_buf(),
            keys,
            doc_file: DocFile::default(),
            journal: JournalParts::default(),
            state: StateFile::default(),
            written_rest: HashMap::new(),
            holding_applying: false,
            held_since: None,
            mark_owed: false,
            store_due: None,
            mark_saved: None,
            acks_due: Vec::new(),
            acks_saved: None,
            replaced: HashSet::new(),
            unsaved_touched: HashMap::new(),
            gate,
            fs,
        }
    }

    fn write_doc(&self, json: &str) -> std::io::Result<()> {
        let closed = self.gate.closed.lock();
        if *closed {
            return Err(std::io::Error::other(
                "sync.json was saved while quitting, so this copy is left alone",
            ));
        }
        write_text(self.fs.as_ref(), &self.dir, DOC, json)
    }

    pub fn on_mark_saved(&mut self, listener: MarkSaved) {
        self.mark_saved = Some(listener);
    }

    pub fn on_acks_saved(&mut self, listener: AcksSaved) {
        self.acks_saved = Some(listener);
    }

    pub fn owe_acks(&mut self, profiles: Vec<String>) {
        for profile in profiles {
            if !self.acks_due.contains(&profile) {
                self.acks_due.push(profile);
            }
        }
        self.mark_owed |= !self.acks_due.is_empty();
    }

    pub fn owe_store_mark(&mut self, mark: String) {
        self.store_due = Some(mark);
        self.mark_owed = true;
    }

    pub fn note_replaced(&mut self, scope: &str) {
        self.replaced.insert(scope.to_owned());
        self.unsaved_touched.remove(scope);
    }

    fn doc_landed(&mut self, doc: &SyncDoc) {
        self.mark_owed = false;
        let (landed, waiting): (Vec<String>, Vec<String>) = std::mem::take(&mut self.acks_due)
            .into_iter()
            .partition(|profile| !doc.profiles.contains_key(profile));
        self.mark_owed = !waiting.is_empty();
        self.acks_due = waiting;
        if !landed.is_empty()
            && let Some(listener) = &self.acks_saved
        {
            listener(landed);
        }
        let landed = doc.extra.get("sessionMark").and_then(Value::as_str);
        if self.store_due.is_some() && self.store_due.as_deref() == landed {
            let mark = self.store_due.take().unwrap_or_default();
            if let Some(listener) = &self.mark_saved {
                listener(mark);
            }
        }
    }

    pub fn owe_mark(&mut self) {
        self.mark_owed = true;
    }

    pub fn mark_owed(&self) -> bool {
        self.mark_owed
    }

    pub fn save_mark(
        &mut self,
        doc: &SyncDoc,
        scopes: &Scopes,
        live: Option<(&str, u64)>,
    ) -> Result<(), String> {
        if !self.mark_owed {
            return Ok(());
        }
        let with_live = |keep_synced_at: bool| {
            let mut value = doc_meta_value(doc, scopes, keep_synced_at);
            if let Some((scope, seq)) = live
                && let Some(Value::Object(seqs)) = value.get_mut("seqs")
            {
                seqs.insert(scope.to_owned(), Value::from(seq));
            }
            versioned(value, "v", state::sync::DOCUMENT_VERSION)
        };
        let json = with_live(true);
        let lasting = with_live(false);
        self.write_doc(&json)
            .map_err(|problem| problem.to_string())?;
        self.doc_file = DocFile {
            json,
            lasting,
            saved_at: state::store::now_ms(),
        };
        self.doc_landed(doc);
        Ok(())
    }

    pub fn read_doc(&mut self) -> Option<SyncDoc> {
        let json = read_text(self.fs.as_ref(), &self.dir, DOC)?;
        let value: Value = serde_json::from_str(&json).ok()?;
        let map = upgraded(value, "v", state::sync::DOCUMENT_VERSION)?;
        self.doc_file.json = json;
        Some(SyncDoc::from_value(&Value::Object(map)))
    }

    fn open_sealed(&self, sealed: Option<String>) -> Option<String> {
        let keys = self.keys.keys()?;
        open_local(&keys, &self.keys, &sealed?)
    }

    fn read_journal(&mut self) -> Vec<Map<String, Value>> {
        let mut found = Vec::new();
        let legacy = read_text(self.fs.as_ref(), &self.dir, JOURNAL);
        self.journal.legacy = legacy.is_some();
        self.journal.bytes = legacy.as_ref().map_or(0, |l| l.len() as u64);
        let mut take = |me: &Self, sealed: Option<String>| {
            let part = me
                .open_sealed(sealed)
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| upgraded(v, "version", PART_VERSION))
                .unwrap_or_default();
            found.push(part);
        };
        take(self, legacy);
        self.journal.parts = Some(0);
        let mut n = 1;
        while let Some(part) = read_text(self.fs.as_ref(), &self.dir, &journal_part(n)) {
            self.journal.parts = Some(n);
            self.journal.bytes += part.len() as u64;
            take(self, Some(part));
            n += 1;
        }
        found
    }

    pub fn load_state(&mut self, doc: &mut SyncDoc) -> Scopes {
        let sealed = read_text(self.fs.as_ref(), &self.dir, STATE);
        let on_disk = sealed.is_some();
        let checkpoint = self
            .open_sealed(sealed)
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| upgraded(v, "version", CHECKPOINT_VERSION))
            .filter(|map| {
                map.get("device")
                    .and_then(Value::as_str)
                    .is_none_or(|setup| Some(setup) == doc.device_id.as_deref())
            })
            .map(|mut map| {
                if !map.get("covers").is_some_and(Value::is_number) {
                    let scopes = Value::Object(map.clone());
                    map = Map::new();
                    map.insert("covers".into(), json!(-1));
                    map.insert("scopes".into(), scopes);
                }
                map
            })
            .unwrap_or_default();
        let covers = checkpoint
            .get("covers")
            .and_then(Value::as_i64)
            .unwrap_or(-1);
        let mut scopes: Scopes = checkpoint
            .get("scopes")
            .and_then(Value::as_object)
            .map(|all| {
                all.iter()
                    .filter_map(|(name, scope)| {
                        ScopeState::from_value(scope).map(|s| (name.clone(), s))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let parts = self.read_journal();
        let device = doc.device_id.clone().unwrap_or_default();
        let live: HashSet<String> = std::iter::once(APP_SCOPE.to_owned())
            .chain(doc.profiles.values().map(|l| profile_scope(&l.sync_id)))
            .collect();
        let mut clock = Clock::new(&device, doc.clock.as_deref());
        if let Some(saved) = checkpoint.get("clock").and_then(Value::as_str) {
            clock.observe(saved);
        }
        let mut batches: BTreeMap<String, Vec<LogFile>> = BTreeMap::new();
        let mut added: HashMap<String, HashSet<String>> = HashMap::new();
        let mut assembly = apply_batches::Assembly::default();
        self.journal.last_id = covers.max(0);
        for part in &parts {
            let id = part.get("id").and_then(Value::as_i64).unwrap_or(0);
            self.journal.last_id = self.journal.last_id.max(id);
            if id <= covers {
                continue;
            }
            if let Some(journal) = part.get("journal").and_then(Value::as_object) {
                for (scope, files) in journal {
                    let list = batches.entry(scope.clone()).or_default();
                    let ids = added.entry(scope.clone()).or_default();
                    for file in files.as_array().into_iter().flatten() {
                        let Ok(file) = serde_json::from_value::<LogFile>(file.clone()) else {
                            continue;
                        };
                        if ids.insert(format!("{}:{}", file.device, file.seq)) {
                            list.push(file);
                        }
                    }
                }
            }
            if (part.get("changes").is_none() && part.get("applying").is_none())
                || part.get("device").and_then(Value::as_str) != doc.device_id.as_deref()
            {
                continue;
            }
            if let Some(c) = part.get("clock").and_then(Value::as_str) {
                clock.observe(c);
            }
            if let Some(changes) = part.get("changes").and_then(Value::as_object) {
                replay_changes(&mut scopes, changes, &live);
            }
            if let Some(applying) = part.get("applying") {
                apply_batches::replay_applying(&mut scopes, applying, &live, &mut assembly);
            }
        }
        self.journal.batches = batches
            .into_iter()
            .filter_map(|(scope, files)| {
                let mine: Vec<LogFile> = files
                    .into_iter()
                    .filter(|f| Some(&f.device) == doc.device_id.as_ref())
                    .collect();
                (!mine.is_empty()).then_some((scope, mine))
            })
            .collect();
        let seqs: BTreeMap<String, u64> = doc
            .extra
            .get("seqs")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| v.as_u64().map(|n| (k.clone(), n)))
                    .collect()
            })
            .unwrap_or_default();
        let names: Vec<String> = seqs
            .keys()
            .cloned()
            .chain(self.journal.batches.keys().cloned())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        for scope in names {
            let state = scopes.entry(scope.clone()).or_default();
            let batches = self
                .journal
                .batches
                .get(&scope)
                .cloned()
                .unwrap_or_default();
            restore_journal(
                state,
                &batches,
                &mut clock,
                seqs.get(&scope).copied().unwrap_or(0),
            );
        }
        for scoped in scopes.values() {
            for record in scoped.records.values() {
                clock.observe(&record.h);
            }
        }
        if doc.device_id.is_some() {
            doc.clock = Some(clock.last());
        }
        self.written_rest = scopes
            .iter()
            .map(|(name, s)| (name.clone(), js_json(&s.rest_value())))
            .collect();
        self.state = StateFile {
            json: String::new(),
            on_disk,
            loaded: true,
            saved_at: state::store::now_ms(),
            wanted: false,
        };
        scopes
    }

    fn counted_parts(&mut self) -> usize {
        if let Some(n) = self.journal.parts {
            return n;
        }
        let mut n = 0;
        while self.fs.exists(&self.dir.join(journal_part(n + 1))) {
            n += 1;
        }
        self.journal.parts = Some(n);
        n
    }

    fn write_part(&mut self, part: Map<String, Value>) -> Result<(), String> {
        let id = (self.journal.last_id + 1).max(state::store::now_ms());
        self.journal.last_id = id;
        let mut part = part;
        part.insert("id".into(), id.into());
        let keys = self.keys.keys().ok_or("Sync isn't set up on this Mac.")?;
        if self.keys.local_unreadable() {
            return Err(
                "This Mac's sync state couldn't be read safely, so sync is paused to keep it."
                    .into(),
            );
        }
        let sealed =
            seal_local(&keys, &versioned(part, "version", PART_VERSION)).ok_or("sealing failed")?;
        let n = self.counted_parts() + 1;
        write_text(self.fs.as_ref(), &self.dir, &journal_part(n), &sealed)
            .map_err(|e| e.to_string())?;
        self.journal.parts = Some(n);
        self.journal.bytes += sealed.len() as u64;
        Ok(())
    }

    pub fn persist_applying(
        &mut self,
        scope: &str,
        device: Option<&str>,
        batch: &apply_batches::ApplyBatch,
    ) -> Result<(), String> {
        for chunk in apply_batches::chunks_of(batch) {
            let mut applying = Map::new();
            applying.insert(scope.to_owned(), Value::Array(vec![chunk]));
            let mut part = Map::new();
            part.insert(
                "device".into(),
                device.map_or(Value::Null, |d| Value::String(d.to_owned())),
            );
            part.insert("applying".into(), Value::Object(applying));
            self.write_part(part)?;
        }
        Ok(())
    }

    pub fn persist_journal(&mut self, scope: &str, batches: &[LogFile]) -> Result<(), String> {
        let list = self.journal.batches.entry(scope.to_owned()).or_default();
        let known: HashSet<u64> = list.iter().map(|f| f.seq).collect();
        let fresh: Vec<LogFile> = batches
            .iter()
            .filter(|f| !known.contains(&f.seq))
            .cloned()
            .collect();
        if fresh.is_empty() {
            return Ok(());
        }
        list.extend(fresh.iter().cloned());
        let mut journal = Map::new();
        journal.insert(
            scope.to_owned(),
            serde_json::to_value(&fresh).unwrap_or(Value::Null),
        );
        let mut part = Map::new();
        part.insert("journal".into(), Value::Object(journal));
        if let Err(problem) = self.write_part(part) {
            let failed: HashSet<u64> = fresh.iter().map(|f| f.seq).collect();
            if let Some(list) = self.journal.batches.get_mut(scope) {
                list.retain(|f| !failed.contains(&f.seq));
                if list.is_empty() {
                    self.journal.batches.remove(scope);
                }
            }
            return Err(problem);
        }
        Ok(())
    }

    pub fn journal_scope_changes(
        &mut self,
        scope: &str,
        state: &mut ScopeState,
        device: Option<&str>,
        clock: &Clock,
        ready: Result<(), String>,
    ) -> bool {
        let (mut records, mut base) = state.take_touched();
        if let Some((kept_records, kept_base)) = self.unsaved_touched.remove(scope) {
            records.extend(kept_records);
            base.extend(kept_base);
        }
        let replace = self.replaced.contains(scope);
        if replace {
            records = state.records.keys().cloned().collect();
            base = state.base.keys().cloned().collect();
        }
        if let Err(problem) = ready {
            log::warn!("[sync] couldn't save the session mark before journalling: {problem}");
            self.unsaved_touched
                .insert(scope.to_owned(), (records, base));
            self.state.wanted = true;
            return false;
        }
        let rest = state.rest_value();
        let rest_json = js_json(&rest);
        if !replace
            && records.is_empty()
            && base.is_empty()
            && self.written_rest.get(scope) == Some(&rest_json)
        {
            return false;
        }
        let record_entries: Map<String, Value> = records
            .iter()
            .map(|k| {
                (
                    k.clone(),
                    state.records.get(k).map_or(Value::Null, |r| {
                        serde_json::to_value(r).unwrap_or(Value::Null)
                    }),
                )
            })
            .collect();
        let base_entries: Map<String, Value> = base
            .iter()
            .map(|k| {
                (
                    k.clone(),
                    state
                        .base
                        .get(k)
                        .map_or(Value::Null, |j| Value::String(j.clone())),
                )
            })
            .collect();
        let mut change = Map::new();
        change.insert("records".into(), Value::Object(record_entries));
        change.insert("base".into(), Value::Object(base_entries));
        change.insert("rest".into(), rest);
        if replace {
            change.insert("replace".into(), Value::Bool(true));
        }
        let mut changes = Map::new();
        changes.insert(scope.to_owned(), Value::Object(change));
        let mut part = Map::new();
        part.insert(
            "device".into(),
            device.map_or(Value::Null, |d| Value::String(d.to_owned())),
        );
        part.insert("clock".into(), Value::String(clock.last()));
        part.insert("changes".into(), Value::Object(changes));
        match self.write_part(part) {
            Ok(()) => {
                self.written_rest.insert(scope.to_owned(), rest_json);
                self.replaced.remove(scope);
                true
            }
            Err(problem) => {
                log::warn!("[sync] couldn't journal this cycle's changes: {problem}");
                self.unsaved_touched
                    .insert(scope.to_owned(), (records, base));
                self.state.wanted = true;
                false
            }
        }
    }

    fn clear_journal(&mut self) {
        self.journal.batches.clear();
        for n in (1..=self.counted_parts()).rev() {
            let _ = self.fs.remove(&self.dir.join(journal_part(n)));
        }
        if self.journal.legacy {
            let _ = write_text(self.fs.as_ref(), &self.dir, JOURNAL, "");
        }
        self.journal.parts = Some(0);
        self.journal.bytes = 0;
        self.journal.legacy = false;
    }

    fn drop_covered_batches(&mut self, seqs: &BTreeMap<String, u64>) {
        self.journal.batches.retain(|scope, list| {
            list.retain(|f| f.seq > seqs.get(scope).copied().unwrap_or(0));
            !list.is_empty()
        });
        if self.journal.batches.is_empty() {
            self.clear_journal();
        }
    }

    pub fn save_doc(&mut self, doc: &SyncDoc, scopes: &Scopes) {
        let json = versioned(
            doc_meta_value(doc, scopes, true),
            "v",
            state::sync::DOCUMENT_VERSION,
        );
        if json == self.doc_file.json {
            return;
        }
        let lasting = versioned(
            doc_meta_value(doc, scopes, false),
            "v",
            state::sync::DOCUMENT_VERSION,
        );
        let now = state::store::now_ms();
        if lasting == self.doc_file.lasting && now - self.doc_file.saved_at < DOC_IDLE_MS {
            return;
        }
        if let Err(problem) = self.write_doc(&json) {
            log::warn!("[sync] couldn't save sync.json: {problem}");
            return;
        }
        self.doc_file = DocFile {
            json,
            lasting,
            saved_at: now,
        };
        self.doc_landed(doc);
    }

    pub fn save_doc_now(&mut self, doc: &SyncDoc, scopes: &Scopes) -> Result<(), String> {
        let json = versioned(
            doc_meta_value(doc, scopes, true),
            "v",
            state::sync::DOCUMENT_VERSION,
        );
        let lasting = versioned(
            doc_meta_value(doc, scopes, false),
            "v",
            state::sync::DOCUMENT_VERSION,
        );
        self.write_doc(&json)
            .map_err(|problem| problem.to_string())?;
        self.doc_file = DocFile {
            json,
            lasting,
            saved_at: state::store::now_ms(),
        };
        self.doc_landed(doc);
        Ok(())
    }

    fn state_due(&mut self) -> bool {
        if self.state.wanted {
            return true;
        }
        if !self.state.loaded {
            return false;
        }
        if self.holding_applying {
            let since = *self.held_since.get_or_insert_with(state::store::now_ms);
            if state::store::now_ms() - since < APPLYING_HOLD_MS {
                return false;
            }
        }
        self.held_since = None;
        self.counted_parts() >= JOURNAL_PARTS_LIMIT
            || self.journal.bytes >= JOURNAL_BYTES_LIMIT
            || state::store::now_ms() - self.state.saved_at >= STATE_EVERY_MS
    }

    pub fn save_state(
        &mut self,
        doc: &SyncDoc,
        scopes: &Scopes,
        clock: Option<&Clock>,
    ) -> Option<SavedRebases> {
        if !doc.enabled {
            if self.state.on_disk || self.state.wanted {
                let _ = write_text(self.fs.as_ref(), &self.dir, STATE, "");
            }
            self.state.json.clear();
            self.state.on_disk = false;
            self.state.wanted = false;
            return None;
        }
        self.holding_applying = apply_batches::holds_applying(scopes.values());
        if !self.state_due() {
            return None;
        }
        self.state.wanted = false;
        self.state.loaded = true;
        let covers = self.journal.last_id;
        let seqs: BTreeMap<String, u64> = scopes.iter().map(|(k, s)| (k.clone(), s.seq)).collect();
        let scope_json = {
            let all: Map<String, Value> = scopes
                .iter()
                .map(|(k, s)| (k.clone(), s.to_value()))
                .collect();
            js_json(&Value::Object(all))
        };
        let mut seen = Clock::new("", doc.clock.as_deref());
        if let Some(clock) = clock {
            seen.observe(&clock.last());
        }
        let mut saved = None;
        if scope_json != self.state.json {
            let keys = self.keys.keys()?;
            if self.keys.local_unreadable() {
                return None;
            }
            let rebases: SavedRebases = scopes
                .iter()
                .map(|(name, s)| (name.clone(), s.rebase_id.clone()))
                .collect();
            if let Err(problem) = self.save_mark(doc, scopes, None) {
                log::warn!("[sync] couldn't save sync.json before the sync state: {problem}");
                self.state.wanted = true;
                return None;
            }
            let setup = js_json(&doc.device_id.clone().map_or(Value::Null, Value::String));
            let text = format!(
                "{{\"covers\":{covers},\"clock\":{},\"device\":{setup},\"scopes\":{scope_json},\"version\":{CHECKPOINT_VERSION}}}",
                js_json(&Value::String(seen.last()))
            );
            let sealed = seal_local(&keys, &text)?;
            if let Err(problem) = write_text(self.fs.as_ref(), &self.dir, STATE, &sealed) {
                log::warn!("[sync] couldn't save the sync state: {problem}");
                return None;
            }
            self.state.json = scope_json;
            self.state.on_disk = true;
            self.replaced.retain(|name| !scopes.contains_key(name));
            self.unsaved_touched
                .retain(|name, _| !scopes.contains_key(name));
            saved = Some(rebases);
        }
        self.state.saved_at = state::store::now_ms();
        self.drop_covered_batches(&seqs);
        saved
    }

    pub fn save(
        &mut self,
        doc: &SyncDoc,
        scopes: &Scopes,
        clock: Option<&Clock>,
    ) -> Option<SavedRebases> {
        self.save_doc(doc, scopes);
        self.save_state(doc, scopes, clock)
    }

    pub fn start_over(&mut self, doc: &SyncDoc, scopes: &Scopes) -> Result<(), String> {
        self.save_doc_now(doc, scopes)?;
        self.clear_journal();
        self.replaced.clear();
        self.unsaved_touched.clear();
        self.state.wanted = true;
        self.save_state(doc, scopes, None);
        Ok(())
    }

    pub fn checkpoint(
        &mut self,
        doc: &SyncDoc,
        scopes: &Scopes,
        clock: Option<&Clock>,
    ) -> Option<SavedRebases> {
        self.save_doc(doc, scopes);
        if self.state.loaded && doc.enabled {
            self.state.wanted = true;
        }
        self.save_state(doc, scopes, clock)
    }
}

fn replay_changes(scopes: &mut Scopes, changes: &Map<String, Value>, live: &HashSet<String>) {
    for (scope, change) in changes {
        if !live.contains(scope) {
            continue;
        }
        let replaced = change.get("replace") == Some(&Value::Bool(true));
        let before = scopes.shift_remove(scope).unwrap_or_default();
        let (mut records, mut base) = if replaced {
            (IndexMap::new(), IndexMap::new())
        } else {
            (before.records.clone(), before.base.clone())
        };
        for (key, record) in change
            .get("records")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            match serde_json::from_value(record.clone()) {
                Ok(parsed) if !record.is_null() => {
                    records.insert(key.clone(), parsed);
                }
                _ => {
                    records.shift_remove(key);
                }
            }
        }
        for (key, json) in change
            .get("base")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            match json.as_str() {
                Some(text) => {
                    base.insert(key.clone(), text.to_owned());
                }
                None => {
                    base.shift_remove(key);
                }
            }
        }
        let mut rest = change
            .get("rest")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let applying = apply_batches::batches_from_rest(&rest, before.applying.as_ref());
        rest.shift_remove("applying");
        rest.shift_remove("applyingIds");
        rest.shift_remove("applyingTrimmed");
        rest.insert("records".into(), json!({}));
        rest.insert("base".into(), json!({}));
        let mut scoped = ScopeState::from_value(&Value::Object(rest)).unwrap_or_default();
        scoped.records = records;
        scoped.base = base;
        scoped.applying = applying;
        scopes.insert(scope.clone(), scoped);
    }
}
