use std::collections::BTreeMap;

use serde_json::Value;
use state::sync::SyncDoc;
use state::sync_engine::scope::{LogFile, Op as LogOp, ScopeState, SyncRecord};
use state::sync_engine::{Clock, canonical};

use super::world::{LinkView, ScopeView, View, World};

pub const CURSOR: &str = "vault";
pub const SCOPE_GEN: &str = "scopeGen";
pub const SESSION_MARK: &str = "sessionMark";
pub const REBASE_SCOPES: &str = "rebaseScopes";
pub const ADDING: &str = "adding";
pub const RETIRE: &str = "retire";

pub fn scope_of(sync_id: &str) -> String {
    format!("p:{sync_id}")
}

pub fn entropy_for(device: &str) -> Vec<u8> {
    let mut out = [0u8; 32];
    for (i, b) in device.bytes().enumerate() {
        out[i % 32] ^= b.wrapping_add(i as u8);
    }
    out[31] ^= 0x5a;
    out.to_vec()
}

fn json_of(value: &str) -> String {
    canonical(&Value::String(value.to_owned()))
}

pub fn cursor(state: &ScopeState) -> u64 {
    state.vv.get(CURSOR).copied().unwrap_or(0)
}

pub struct Cycled {
    pub session_writes: u64,
    pub aborted: bool,
}

pub enum Durable<'a> {
    Outgoing(&'a ScopeState, &'a LogFile, u64),
}

fn record(clock: &mut Clock, value: Option<&str>, device: &str, n: u64) -> SyncRecord {
    SyncRecord {
        h: clock.tick(),
        v: value.map_or(Value::Null, |v| Value::String(v.to_owned())),
        o: (device.to_owned(), n),
    }
}

fn record_value(record: &SyncRecord) -> Option<String> {
    record.v.as_str().map(str::to_owned)
}

fn apply_to_session(world: &World, profile: &str, key: &str, value: Option<&str>) -> bool {
    if !world.outside(&format!("session:apply:{profile}:{key}")) {
        return false;
    }
    world.synced_into_session(profile, key);
    world.session_edit(|s| {
        let Some(pins) = s.profiles.get_mut(profile) else {
            return;
        };
        match value {
            Some(v) => {
                pins.insert(key.to_owned(), v.to_owned());
            }
            None => {
                pins.remove(key);
            }
        }
    });
    true
}

pub fn cycle_scope(
    world: &World,
    profile: &str,
    scope: &str,
    state: &mut ScopeState,
    me: &str,
    persist: &mut dyn FnMut(Durable<'_>) -> bool,
) -> Cycled {
    let mut clock = Clock::new(me, None);
    for known in state.records.values() {
        clock.observe(&known.h);
    }
    for file in state.journal.iter().flatten() {
        for op in &file.ops {
            clock.observe(&op.h);
        }
    }
    let mut out = Cycled {
        session_writes: 0,
        aborted: false,
    };
    if let Some(unsent) = state.journal.take() {
        for file in &unsent {
            for op in &file.ops {
                if !world.publish(scope, &op.k, op.v.as_str(), me) {
                    state.journal = Some(unsent.clone());
                    out.aborted = true;
                    return out;
                }
            }
        }
    }
    let remote: Vec<_> = world
        .vault
        .lock()
        .ops
        .iter()
        .filter(|op| op.n > cursor(state) && op.scope == scope)
        .cloned()
        .collect();
    for op in remote {
        let known = state
            .records
            .get(&op.key)
            .is_some_and(|r| r.v.as_str() == op.value.as_deref());
        if !known
            || state.base.get(&op.key).map(String::as_str)
                != op.value.as_deref().map(json_of).as_deref()
        {
            let here = world
                .session
                .lock()
                .profiles
                .get(profile)
                .and_then(|pins| pins.get(&op.key).cloned());
            if here.as_deref() != op.value.as_deref() {
                if !apply_to_session(world, profile, &op.key, op.value.as_deref()) {
                    out.aborted = true;
                    return out;
                }
                out.session_writes += 1;
            }
            state.put_record(
                &op.key,
                record(&mut clock, op.value.as_deref(), &op.device, op.n),
            );
            match &op.value {
                Some(v) => state.put_base(&op.key, json_of(v)),
                None => state.drop_base(&op.key),
            }
        }
        state.vv.insert(CURSOR.to_owned(), op.n);
    }
    let Some(pins) = world.session.lock().profiles.get(profile).cloned() else {
        return out;
    };
    let rebasing = state.rebase.is_some();
    let mut ops: Vec<(String, Option<String>)> = Vec::new();
    for (key, value) in &pins {
        if state.base.get(key) == Some(&json_of(value)) {
            continue;
        }
        if rebasing && let Some(known) = state.records.get(key).cloned() {
            let wanted = record_value(&known);
            if wanted.as_deref() != Some(value.as_str()) {
                if !apply_to_session(world, profile, key, wanted.as_deref()) {
                    out.aborted = true;
                    return out;
                }
                out.session_writes += 1;
            }
            match wanted {
                Some(v) => state.put_base(key, json_of(&v)),
                None => state.drop_base(key),
            }
            continue;
        }
        ops.push((key.clone(), Some(value.clone())));
    }
    let gone: Vec<String> = state
        .base
        .keys()
        .filter(|key| !pins.contains_key(*key))
        .cloned()
        .collect();
    for key in gone {
        if rebasing {
            let restore = state.records.get(&key).and_then(record_value);
            if let Some(v) = restore {
                if !apply_to_session(world, profile, &key, Some(&v)) {
                    out.aborted = true;
                    return out;
                }
                out.session_writes += 1;
            } else {
                state.drop_base(&key);
            }
            continue;
        }
        ops.push((key, None));
    }
    if !ops.is_empty() {
        let seq = state.seq + 1;
        let file = LogFile {
            v: 1,
            kind: "log".into(),
            device: me.to_owned(),
            seq,
            at: 0,
            ops: ops
                .iter()
                .map(|(k, v)| LogOp {
                    k: k.clone(),
                    h: clock.tick(),
                    v: v.as_ref().map_or(Value::Null, |v| Value::String(v.clone())),
                })
                .collect(),
        };
        state.seq = seq;
        state.journal = Some(vec![file.clone()]);
        for (key, value) in &ops {
            state.put_record(key, record(&mut clock, value.as_deref(), me, seq));
            match value {
                Some(v) => state.put_base(key, json_of(v)),
                None => state.drop_base(key),
            }
        }
        if !persist(Durable::Outgoing(state, &file, out.session_writes)) {
            out.aborted = true;
            return out;
        }
        for (key, value) in &ops {
            if !world.publish(scope, key, value.as_deref(), me) {
                out.aborted = true;
                return out;
            }
        }
        state.journal = None;
    }
    if rebasing {
        state.rebase = None;
        state.rebase_id = None;
        out.session_writes += 1;
    }
    out
}

pub fn holds_base(scopes: &BTreeMap<String, ScopeState>) -> bool {
    scopes.values().any(|s| !s.base.is_empty())
}

pub fn session_mark(doc: &SyncDoc) -> Option<&str> {
    doc.extra.get(SESSION_MARK).and_then(Value::as_str)
}

pub fn set_mark(doc: &mut SyncDoc, mark: &str) {
    doc.extra
        .insert(SESSION_MARK.to_owned(), Value::String(mark.to_owned()));
}

pub fn scope_view(state: &ScopeState, sgen: Option<String>) -> ScopeView {
    ScopeView {
        sgen,
        records: state
            .records
            .iter()
            .map(|(k, r)| (k.clone(), record_value(r).map(|v| format!("{v}@{}", r.o.0))))
            .collect(),
        base: state
            .base
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        rebasing: state.rebase.is_some(),
    }
}

pub fn doc_view(doc: &SyncDoc, setup: Option<String>) -> View {
    let links = doc
        .profiles
        .iter()
        .map(|(profile, link)| LinkView {
            profile: profile.clone(),
            sync_id: link.sync_id.clone(),
            sgen: link
                .extra
                .get(SCOPE_GEN)
                .and_then(Value::as_str)
                .map(str::to_owned),
            enabled: link.enabled && link.extra.get(ADDING) != Some(&Value::Bool(true)),
            retiring: link.extra.get(RETIRE) == Some(&Value::Bool(true)),
        })
        .collect();
    View {
        enabled: doc.enabled,
        device: doc.device_id.clone(),
        setup,
        folder: doc.folder.clone(),
        links,
        scopes: BTreeMap::new(),
        mark: session_mark(doc).map(str::to_owned),
    }
}
