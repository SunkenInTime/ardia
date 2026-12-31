use serde_json::{Map, Value};
use state::actions::Action;
use state::sync::SyncDoc;
use state::sync_engine::scope::start_rebase;
use state::{BrowserState, ProfileId};

use super::commits::Writer;
use super::host::SyncHost;
use super::store::Scopes;

const SESSION_MARK: &str = "sessionMark";
const REBASE_SCOPES: &str = "rebaseScopes";
const RETIRE: &str = "retire";

fn new_id(prefix: &str) -> String {
    format!("{prefix}-{}", uuid::Uuid::new_v4().simple())
}

pub fn session_mark(doc: &SyncDoc) -> Option<&str> {
    doc.extra.get(SESSION_MARK).and_then(Value::as_str)
}

pub fn rebase_scopes(doc: &SyncDoc) -> Vec<(String, String)> {
    doc.extra
        .get(REBASE_SCOPES)
        .and_then(Value::as_object)
        .map(|owed| {
            owed.iter()
                .filter_map(|(name, id)| Some((name.clone(), id.as_str()?.to_owned())))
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
        .map(|(name, id)| (name, Value::String(id)))
        .collect();
    doc.extra
        .insert(REBASE_SCOPES.to_owned(), Value::Object(map));
}

pub fn dormant_link(doc: &SyncDoc, state: &BrowserState, id: &str) -> bool {
    doc.profiles
        .get(id)
        .is_some_and(|link| link.extra.get(RETIRE) != Some(&Value::Bool(true)))
        && !state.profiles.contains_key(&ProfileId::new(id))
}

pub fn retire_deleted_profile(doc: &mut SyncDoc, profile: &str) -> bool {
    let Some(link) = doc.profiles.get_mut(profile) else {
        return false;
    };
    if link.extra.get(RETIRE) == Some(&Value::Bool(true)) {
        return false;
    }
    link.extra.insert(RETIRE.to_owned(), Value::Bool(true));
    true
}

pub(super) fn prepare_cycle(
    inner: &mut super::Inner,
    host: &SyncHost,
    state: &BrowserState,
    note_spaces: impl FnOnce(&mut SyncDoc, &BrowserState),
) {
    let mut meta = inner.doc.lock();
    let retired = settle_retired(&mut meta, state);
    if !retired.superseded.is_empty() {
        host.post_action(Action::ForgetSyncRetired {
            profiles: retired.superseded,
        });
    }
    inner.writer.owe_acks(retired.unlinked);
    note_spaces(&mut meta, state);
    super::links::app_scope_of(
        &mut meta,
        &mut inner.scopes,
        inner.writer.outside().clocks(),
    );
    super::links::freeze_removals(&mut meta, &inner.scopes, state);
}

pub fn owe_rebase(doc: &mut SyncDoc, scopes: &mut Scopes, names: &[String]) {
    let recovery = new_id("rb");
    for name in names {
        if let Some(scoped) = scopes.get_mut(name) {
            start_rebase(scoped, Some(recovery.clone()));
        }
    }
    let mut owed = rebase_scopes(doc);
    for name in names {
        match owed.iter_mut().find(|(n, _)| n == name) {
            Some(entry) => entry.1 = recovery.clone(),
            None => owed.push((name.clone(), recovery.clone())),
        }
    }
    set_rebase_scopes(doc, owed);
}

pub fn write_store_mark(host: &super::host::SyncHost, mark: String) {
    if host.quitting() {
        return;
    }
    host.post_action(Action::SetSyncMark { mark });
}

fn mark_session_with(doc: &mut SyncDoc, writer: &mut Writer, mark: String) {
    doc.extra
        .insert(SESSION_MARK.to_owned(), Value::String(mark.clone()));
    writer.owe_mark(mark);
}

pub fn mark_new_sync(doc: &mut SyncDoc, writer: &mut Writer, here: &str) {
    let mark = if here.is_empty() {
        new_id("sm")
    } else {
        here.to_owned()
    };
    mark_session_with(doc, writer, mark);
}

pub struct Retired {
    pub changed: bool,
    pub superseded: Vec<String>,
    pub unlinked: Vec<String>,
}

pub fn settle_retired(doc: &mut SyncDoc, state: &BrowserState) -> Retired {
    let mut out = Retired {
        changed: false,
        superseded: Vec::new(),
        unlinked: Vec::new(),
    };
    for id in state.sync_retired() {
        let here = state.profiles.contains_key(&ProfileId::new(id.as_str()));
        match doc.profiles.get(&id) {
            _ if here => out.superseded.push(id),
            None => out.unlinked.push(id),
            Some(_) => out.changed |= retire_deleted_profile(doc, &id),
        }
    }
    out
}

pub fn deleted_here(state: &BrowserState, profile: &str) -> bool {
    !state.profiles.contains_key(&ProfileId::new(profile))
        && state.sync_retired().iter().any(|id| id == profile)
}

fn holds_base(scopes: &Scopes) -> bool {
    scopes.values().any(|scoped| !scoped.base.is_empty())
}

pub fn settle_launch_mark(
    doc: &mut SyncDoc,
    scopes: &mut Scopes,
    writer: &mut Writer,
    state: &BrowserState,
) -> bool {
    let retired = settle_retired(doc, state).changed;
    let missing = doc
        .profiles
        .keys()
        .filter(|id| dormant_link(doc, state, id))
        .count();
    telemetry::counts::raise("sync_profiles_missing_here", missing as u64);
    let here = state.sync_mark().to_owned();
    let unmarked = session_mark(doc).is_none();
    let stale = if unmarked {
        holds_base(scopes)
    } else {
        session_mark(doc) != Some(here.as_str())
    };
    let mut owed = retired;
    if stale {
        let names: Vec<String> = scopes.keys().cloned().collect();
        owe_rebase(doc, scopes, &names);
        telemetry::counts::count("sync_session_rebases");
        if unmarked {
            doc.extra
                .insert(SESSION_MARK.to_owned(), Value::String(new_id("sm")));
        }
        owed = true;
    } else if unmarked {
        mark_new_sync(doc, writer, &here);
        owed = true;
    }
    resume_rebases(doc, scopes);
    owed
}

pub fn resume_rebases(doc: &SyncDoc, scopes: &mut Scopes) {
    for (name, recovery) in rebase_scopes(doc) {
        if let Some(scoped) = scopes.get_mut(&name)
            && scoped.rebase_id.as_deref() != Some(recovery.as_str())
        {
            start_rebase(scoped, Some(recovery));
        }
    }
}

pub fn moved(doc: &mut SyncDoc, writer: &mut Writer, session_writes: u64) {
    if session_writes > 0 {
        mark_session_with(doc, writer, new_id("sm"));
    }
}

pub fn rebase_recorded(doc: &mut SyncDoc, saved: impl Fn(&str) -> Option<Option<String>>) {
    let owed = rebase_scopes(doc);
    if owed.is_empty() {
        return;
    }
    let left: Vec<(String, String)> = owed
        .iter()
        .filter(|(name, recovery)| {
            saved(name).is_some_and(|known| known.as_deref() != Some(recovery.as_str()))
        })
        .cloned()
        .collect();
    if left.len() != owed.len() {
        set_rebase_scopes(doc, left);
    }
}
