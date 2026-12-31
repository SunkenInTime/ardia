use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use state::sync::SyncDoc;
use state::sync_engine::scope::{
    Adapter, ApplyRecords, ExtractContext, Extraction, SyncRecord, pull_settled,
};
use state::sync_engine::{IndexMap, IndexSet};
use state::{BrowserState, ProfileId};
use sync_protocol::spaces::{
    COMPUTER, COMPUTER_SPACES, DELETED, HELD, OTHER_COMPUTERS, SPACES_SCOPE,
};

use super::{AdapterMemory, CycleContext, DEVICE, record_id};
use crate::Scopes;

const LEDGER: &str = "spaces";

fn random_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn hold_of(id: &str) -> String {
    format!("{COMPUTER_SPACES}hold-{id}")
}

fn accounted_for() -> Value {
    json!({ HELD: [], OTHER_COMPUTERS: [] })
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct OldHold {
    written: String,
    had: BTreeSet<String>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Ledger {
    id: String,
    machine: Option<String>,
    log: String,
    wrote: BTreeSet<String>,
    old_holds: IndexMap<String, OldHold>,
    has: IndexMap<String, BTreeSet<String>>,
    deleted: Map<String, Value>,
    setup: String,
    synced_in: IndexMap<String, String>,
}

impl Ledger {
    fn of(doc: &SyncDoc) -> Self {
        let saved = doc.extra.get(LEDGER).cloned().unwrap_or_default();
        serde_json::from_value(saved).unwrap_or_default()
    }

    fn save(&self, doc: &mut SyncDoc) {
        doc.extra.insert(LEDGER.to_owned(), json!(self));
    }

    fn holds(&self, space: &str) -> bool {
        self.has.values().any(|spaces| spaces.contains(space))
    }

    fn all_held(&self) -> BTreeSet<String> {
        self.has.values().flatten().cloned().collect()
    }

    fn deleted_here(&self) -> Map<String, Value> {
        let mut deleted = self.deleted.clone();
        deleted.retain(|space, _| self.synced_in.get(space) == Some(&self.setup));
        deleted
    }

    fn take_new_id(&mut self) {
        self.id = random_id();
        self.wrote.clear();
    }

    fn key(&self) -> String {
        format!("{COMPUTER_SPACES}{}", self.id)
    }

    fn note_own_writes(&mut self, said: Option<&SyncRecord>) {
        if let Some(said) = said.filter(|said| said.o.0 == self.log) {
            self.wrote.insert(said.h.clone());
        }
    }

    fn wrote_last(&self, said: &SyncRecord) -> bool {
        self.wrote.last().is_none_or(|last| said.h >= *last)
    }

    fn wrote(&self, said: &SyncRecord) -> bool {
        said.o.0 == self.log || self.wrote.contains(&said.h)
    }
}

pub fn computer_id(doc: &SyncDoc) -> String {
    Ledger::of(doc).id
}

pub fn was_synced(doc: &SyncDoc, profile: &ProfileId) -> bool {
    let id = profile.as_str();
    doc.profiles.contains_key(id) || Ledger::of(doc).has.contains_key(id)
}

pub fn copied_from_elsewhere(doc: &SyncDoc, machine: &Option<String>) -> bool {
    let made_on = Ledger::of(doc).machine;
    made_on.is_some() && machine.is_some() && made_on != *machine
}

pub fn note_spaces(
    doc: &mut SyncDoc,
    state: &BrowserState,
    machine: &Option<String>,
    setup: &str,
    now: i64,
) {
    let mut ledger = Ledger::of(doc);
    if ledger.id.is_empty() || copied_from_elsewhere(doc, machine) {
        ledger.take_new_id();
        ledger.old_holds.clear();
    }
    ledger.machine = machine.clone().or(ledger.machine);
    ledger.setup = setup.to_owned();
    for (profile, link) in &doc.profiles {
        let synced_in = ledger.synced_in.entry(link.sync_id.clone());
        synced_in.or_insert_with(|| setup.to_owned());
        if state
            .profiles
            .contains_key(&ProfileId::new(profile.as_str()))
        {
            ledger.deleted.shift_remove(&link.sync_id);
        }
        if !ledger.deleted.contains_key(&link.sync_id) {
            let spaces = ledger.has.entry(profile.clone()).or_default();
            spaces.insert(link.sync_id.clone());
        }
    }
    let gone = |id: &String| !state.profiles.contains_key(&ProfileId::new(id.as_str()));
    for profile in state.sync_deleted().into_iter().filter(gone) {
        for space in ledger.has.shift_remove(&profile).unwrap_or_default() {
            if !ledger.holds(&space) {
                ledger.deleted.insert(space, json!(now));
            }
        }
    }
    ledger.save(doc);
}

fn said<'a>(scopes: &'a Scopes, ledger: &Ledger) -> Option<&'a SyncRecord> {
    scopes.get(SPACES_SCOPE)?.records.get(&ledger.key())
}

pub fn log_of_this_launch(
    doc: &mut SyncDoc,
    scopes: &mut Scopes,
    memory: &mut AdapterMemory,
) -> String {
    let mut ledger = Ledger::of(doc);
    ledger.note_own_writes(said(scopes, &ledger));
    let current: &mut Option<String> = memory.slot(LEDGER);
    if current.as_ref() != Some(&ledger.log) || !scopes.contains_key(SPACES_SCOPE) {
        scopes.shift_remove(SPACES_SCOPE);
        ledger.log = random_id();
        *current = Some(ledger.log.clone());
    }
    ledger.save(doc);
    ledger.log
}

pub fn became_another_computer(doc: &mut SyncDoc, scopes: &Scopes) -> bool {
    let mut ledger = Ledger::of(doc);
    let said = said(scopes, &ledger);
    let someone_else_wrote = said.is_some_and(|said| !ledger.wrote(said));
    ledger.note_own_writes(said);
    if someone_else_wrote {
        let hold = hold_of(&ledger.id);
        let written = scopes[SPACES_SCOPE].records.get(&hold);
        if let Some(own) = written.filter(|written| written.o.0 == ledger.log) {
            let old = OldHold {
                written: own.h.clone(),
                had: ledger.all_held(),
            };
            ledger.old_holds.insert(hold, old);
        }
        ledger.take_new_id();
    }
    ledger.save(doc);
    someone_else_wrote
}

pub struct ComputerSpacesAdapter {
    ledger: Ledger,
    own: Value,
    devices: Arc<IndexMap<String, SyncRecord>>,
    pulled: bool,
}

impl ComputerSpacesAdapter {
    pub fn new(cx: &CycleContext) -> Self {
        let doc = cx.doc.lock();
        let ledger = Ledger::of(&doc);
        let mut own = json!({ DELETED: ledger.deleted_here() });
        if !doc.joining {
            own[HELD] = json!(ledger.all_held());
        }
        ComputerSpacesAdapter {
            ledger,
            own,
            devices: cx.app_records.clone(),
            pulled: false,
        }
    }

    fn says_for_devices(&self, cx: &ExtractContext) -> IndexMap<String, Value> {
        let live = self
            .devices
            .iter()
            .filter(|(key, device)| key.starts_with(DEVICE) && !device.v.is_null());
        live.map(|(key, device)| {
            let says = device.v["k"] == "phone"
                || device.v[COMPUTER].as_str().is_some_and(|id| {
                    let said = format!("{COMPUTER_SPACES}{id}");
                    said == self.ledger.key() || cx.known(&said)
                });
            let stand_in = if says { accounted_for() } else { json!({}) };
            let id = record_id(DEVICE, key);
            (format!("{COMPUTER_SPACES}{id}"), stand_in)
        })
        .collect()
    }
}

impl Adapter for ComputerSpacesAdapter {
    fn prefix(&self) -> &str {
        COMPUTER_SPACES
    }

    fn extract(&mut self, cx: &ExtractContext) -> Option<Extraction> {
        if !std::mem::replace(&mut self.pulled, true) {
            return None;
        }
        let mine = self.ledger.key();
        let hold = hold_of(&self.ledger.id);
        let said = cx.state().records.get(&mine);
        let said_last = said.is_some_and(|said| self.ledger.wrote_last(said));
        let list = |held: Value| match self.own.get(HELD) {
            Some(_) => json!({ HELD: held, OTHER_COMPUTERS: [] }),
            None => json!({}),
        };
        let has = list(self.own[HELD].clone());
        if !pull_settled(cx.state()) {
            let up_to_date = said_last && said.is_some_and(|said| said.v[HELD] == self.own[HELD]);
            let waits = (!up_to_date).then_some((hold, has));
            return Some(Extraction::of(waits.into_iter().collect()).ignoring(|_| true));
        }
        if said.is_some_and(|said| !self.ledger.wrote(said)) {
            return None;
        }
        let mut own = self.own.clone();
        let mut records = self.says_for_devices(cx);
        if said.is_some() && !said_last {
            records.insert(hold, has);
        } else if cx.known(&hold) {
            records.insert(hold, accounted_for());
        }
        for (key, old) in &self.ledger.old_holds {
            let joined = self.own.get(HELD).is_some();
            if joined && cx.stamp(key) == Some(old.written.as_str()) {
                records.insert(key.clone(), list(json!(old.had)));
            }
        }
        let known = cx.state().records.keys().chain(records.keys());
        let others: BTreeSet<&str> = known
            .filter(|key| **key != mine)
            .map(|key| record_id(COMPUTER_SPACES, key))
            .collect();
        own[OTHER_COMPUTERS] = json!(others);
        records.insert(mine, own);
        records.retain(|key, says| cx.remote(key) != Some(says));
        Some(Extraction::of(records).ignoring(|_| true))
    }

    fn apply(
        &mut self,
        _visible: &IndexMap<String, Value>,
        _changed: &IndexSet<String>,
        _records: &ApplyRecords,
    ) -> bool {
        true
    }
}
