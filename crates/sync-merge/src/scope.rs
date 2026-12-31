use super::canon::{canonical, utf16_len, utf16_order};
pub use super::canon::{log_payload, snapshot_payload};
use super::hlc::{Clock, Hlc, MOST_CLOCK_LEAD, hlc_wall, is_hlc};
use crate::Millis;
use crate::json::Fields;
pub use crate::outgoing::{as_float, flush, recover_removed_outgoing};
use indexmap::{IndexMap, IndexSet};
use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

mod apply_records;
mod drops;
mod extraction;
mod interrupted;
mod key_lists;
mod parts;
mod settled;
mod superseded;
mod turns;
mod waits;
pub use apply_records::ApplyRecords;
pub use drops::drop_keys;
pub use parts::{Outline, Overview, PART_BYTES};
pub use settled::Inputs;
pub use turns::put_back;
pub use waits::{
    has_refused_files, holds_back, note_file_health, note_saved_waits, pull_settled, restore_saved,
};

pub type Origin = (String, u64);

fn lenient_millis<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Millis, D::Error> {
    crate::json::millis(deserializer)
}

fn applying_batches<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<super::apply_batches::ApplyBatch>>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let batches = super::apply_batches::valid_batches(Some(&value));
    Ok((!batches.is_empty()).then_some(batches))
}

fn lenient_count<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(count_of(&value).unwrap_or(0))
}

fn count_of(value: &Value) -> Option<u64> {
    let n = value.as_f64()?;
    (n.is_finite() && n >= 0.0 && n.fract() == 0.0 && n <= 9_007_199_254_740_991.0)
        .then_some(n as u64)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncRecord {
    pub h: Hlc,
    pub v: Value,
    pub o: Origin,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Op {
    pub k: String,
    pub h: Hlc,
    pub v: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogFile {
    pub v: u8,
    pub kind: String,
    pub device: String,
    pub seq: u64,
    pub at: Millis,
    pub ops: Vec<Op>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotFile {
    pub v: u8,
    pub kind: String,
    pub device: String,
    pub at: Millis,
    pub vv: BTreeMap<String, u64>,
    pub seen: BTreeMap<String, Millis>,
    pub records: IndexMap<String, SyncRecord>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SyncFile {
    Log(LogFile),
    Snapshot(SnapshotFile),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    Log,
    Snapshot,
    Bad,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileMeta {
    pub d: String,
    pub k: FileKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vv: Option<BTreeMap<String, u64>>,
    #[serde(deserialize_with = "lenient_millis")]
    pub at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<u64>,
}

#[derive(Default)]
struct BaseIndex(HashMap<String, Vec<usize>>);

impl BaseIndex {
    fn add(&mut self, key: &str, index: usize) {
        if let Some((prefix, _)) = key.split_once(':') {
            if let Some(bucket) = self.0.get_mut(prefix) {
                bucket.push(index);
            } else {
                self.0.insert(prefix.to_owned(), vec![index]);
            }
        }
    }
}

#[derive(Default)]
pub struct ScopeRuntime {
    base_index: Option<OnceLock<BaseIndex>>,
    extracted: HashMap<String, (u64, u64, bool)>,
    base_writes: HashMap<String, u64>,
    single_apply: Option<(String, String)>,
    touched: Option<(HashSet<String>, HashSet<String>)>,
    settling: parking_lot::Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    pub(crate) recovering: HashSet<String>,
    pub(crate) reapplied: u64,
    pub(crate) owed: Vec<super::apply_batches::ApplyBatch>,
    pub(crate) steps_dropped: u64,
    pub(crate) applies_waited: u64,
    has_pulled: bool,
    session_writes_at_start: Option<(Vec<String>, Vec<u64>)>,
    rebases_finished: u64,
    stamps_refused: u64,
    retry_at: HashMap<String, Millis>,
    replaced: Option<interrupted::Replaced>,
    lost: HashMap<String, interrupted::Lost>,
    interruptions: u32,
    snapshot_wait: Option<turns::Wait>,
    clock: waits::ClockWatch,
    record_keys: key_lists::KeyLists,
    base_keys: key_lists::KeyLists,
    settled: settled::Settled,
}

impl std::fmt::Debug for ScopeRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScopeRuntime").finish()
    }
}

// TRUSTED: a clone starts from empty per-session caches; no verified code reads ScopeRuntime and the scope tests cover the reset.
impl Clone for ScopeRuntime {
    fn clone(&self) -> Self {
        ScopeRuntime::default()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeState {
    #[serde(default)]
    pub records: IndexMap<String, SyncRecord>,
    #[serde(default)]
    pub base: IndexMap<String, String>,
    #[serde(default)]
    pub unapplied: Vec<String>,
    #[serde(default)]
    pub vv: BTreeMap<String, u64>,
    #[serde(default)]
    pub extra: BTreeMap<String, Vec<u64>>,
    #[serde(default)]
    pub files: IndexMap<String, FileMeta>,
    #[serde(default)]
    pub damaged: IndexMap<String, Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_since: Option<IndexMap<String, Millis>>,
    #[serde(default, deserialize_with = "lenient_count")]
    pub seq: u64,
    #[serde(default)]
    pub outbox: Vec<Op>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub skipped_oversized: IndexMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journal: Option<Vec<LogFile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_inspected: Option<Vec<String>>,
    #[serde(default)]
    pub seen: BTreeMap<String, Millis>,
    #[serde(default)]
    pub joined: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub await_remote: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub await_since: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rebase: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rebase_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apply_as: Option<IndexMap<String, String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "applying_batches"
    )]
    pub applying: Option<Vec<super::apply_batches::ApplyBatch>>,
    #[serde(default, deserialize_with = "lenient_millis")]
    pub snapshot_at: Millis,
    #[serde(default, deserialize_with = "lenient_count")]
    pub pending: u64,
    #[serde(flatten)]
    pub other: Fields,
    #[serde(skip)]
    pub runtime: ScopeRuntime,
}

// TRUSTED: compares only the persisted merge fields; no verified code compares scope states and the scope tests pin which fields count.
impl PartialEq for ScopeState {
    fn eq(&self, other: &Self) -> bool {
        self.records == other.records
            && self.base == other.base
            && self.vv == other.vv
            && self.extra == other.extra
            && self.seq == other.seq
            && self.skipped_oversized == other.skipped_oversized
            && self.joined == other.joined
    }
}

impl ScopeState {
    pub fn from_value(value: &Value) -> Option<ScopeState> {
        let fields = value.as_object()?;
        if !fields.get("records").is_some_and(Value::is_object)
            || !fields.get("base").is_some_and(Value::is_object)
        {
            return None;
        }
        let mut cleaned = fields.clone();
        cleaned.remove("applyingIds");
        cleaned.remove("applyingTrimmed");
        let mut state: ScopeState = serde_json::from_value(Value::Object(cleaned)).ok()?;
        let mut files = std::mem::take(&mut state.files);
        files.retain(|_, file| match file.k {
            FileKind::Log => file.s.is_none_or(|seq| is_applied(&state, (&file.d, seq))),
            FileKind::Snapshot => file.vv.as_ref().is_none_or(|vv| dominates(&state.vv, vv)),
            FileKind::Bad => true,
        });
        state.files = files;
        Some(state)
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    pub fn same_rest(&self, other: &ScopeState) -> bool {
        super::rest::same_rest(self, other)
    }

    pub fn rest_value(&self) -> Value {
        super::rest::rest_value(self)
    }

    pub fn put_record(&mut self, key: &str, record: SyncRecord) {
        if self
            .skipped_oversized
            .get(key)
            .is_some_and(|stamp| stamp != &record.h)
        {
            self.skipped_oversized.shift_remove(key);
        }
        let old = self.records.insert(key.to_owned(), record);
        self.runtime.count_record_write(key, old.is_none());
        self.runtime.keep_replaced(key, old);
        if let Some((records, _)) = &mut self.runtime.touched {
            records.insert(key.to_owned());
        }
    }

    pub fn drop_record(&mut self, key: &str) {
        self.skipped_oversized.shift_remove(key);
        let old = self.records.shift_remove(key);
        if old.is_some() {
            self.runtime.count_record_write(key, true);
            self.runtime.keep_replaced(key, old);
            if let Some((records, _)) = &mut self.runtime.touched {
                records.insert(key.to_owned());
            }
        }
    }

    fn count_base_write(&mut self, key: &str, keys_changed: bool) {
        self.runtime.settled.count_write();
        if keys_changed {
            self.runtime.base_keys.forget_of(key);
        }
        if let Some((_, base)) = &mut self.runtime.touched {
            base.insert(key.to_owned());
        }
        for (prefix, count) in self.runtime.base_writes.iter_mut() {
            if key.starts_with(prefix.as_str()) {
                *count += 1;
            }
        }
        if let Some((prefix, _)) = &self.runtime.single_apply
            && key.starts_with(prefix.as_str())
        {
            self.runtime.single_apply = None;
        }
    }

    pub fn put_base(&mut self, key: &str, json: String) {
        if self.base.get(key) == Some(&json) {
            return;
        }
        let (index, previous) = self.base.insert_full(key.to_owned(), json);
        if previous.is_none()
            && let Some(buckets) = self.runtime.base_index.as_mut().and_then(OnceLock::get_mut)
        {
            buckets.add(key, index);
        }
        self.count_base_write(key, previous.is_none());
    }

    pub fn drop_base(&mut self, key: &str) {
        if self.base.shift_remove(key).is_some() {
            if let Some(index) = &mut self.runtime.base_index {
                index.take();
            }
            self.count_base_write(key, true);
        }
    }

    pub fn base_writes_under(&mut self, prefix: &str) -> u64 {
        *self
            .runtime
            .base_writes
            .entry(prefix.to_owned())
            .or_insert(0)
    }

    pub fn track_touched(&mut self) {
        self.runtime.touched = Some((HashSet::new(), HashSet::new()));
    }

    pub fn take_touched(&mut self) -> (HashSet<String>, HashSet<String>) {
        self.runtime.touched.take().unwrap_or_default()
    }

    pub fn visible(&self, prefix: &str) -> IndexMap<String, Value> {
        self.records_with(prefix)
            .into_iter()
            .filter(|(_, record)| !record.v.is_null())
            .map(|(key, record)| (key.clone(), record.v.clone()))
            .collect()
    }

    pub fn records_with(&self, prefix: &str) -> Vec<(&String, &SyncRecord)> {
        let kept = &self.runtime.record_keys;
        let scan = || {
            self.records
                .iter()
                .filter(|(key, _)| key.starts_with(prefix))
        };
        if let Some(keys) = kept.under(prefix) {
            debug_assert!(keys.iter().eq(scan().map(|(key, _)| key)));
            return keys
                .iter()
                .filter_map(|key| self.records.get_key_value(key))
                .collect();
        }
        let found: Vec<_> = scan().collect();
        kept.keep(prefix, found.iter().map(|(key, _)| *key));
        found
    }

    pub fn base_keys_with(&self, prefix: &str) -> Vec<String> {
        self.matching_base_keys(prefix, |_| true)
    }

    fn matching_base_keys(&self, prefix: &str, include: impl Fn(&str) -> bool) -> Vec<String> {
        let kept = &self.runtime.base_keys;
        if let Some(keys) = kept.under(prefix) {
            let scan = || self.base.keys().filter(|key| key.starts_with(prefix));
            debug_assert!(keys.iter().eq(scan()));
            return keys.iter().filter(|key| include(key)).cloned().collect();
        }
        let keys = self.scan_base_keys(prefix);
        kept.keep(prefix, keys.iter().copied());
        keys.into_iter()
            .filter(|key| include(key))
            .cloned()
            .collect()
    }

    fn scan_base_keys(&self, prefix: &str) -> Vec<&String> {
        let matches = |key: &&String| key.starts_with(prefix);
        let (Some(index), Some((bucket, _))) = (&self.runtime.base_index, prefix.split_once(':'))
        else {
            return self.base.keys().filter(matches).collect();
        };
        let buckets = index.get_or_init(|| {
            let mut buckets = BaseIndex::default();
            for (i, key) in self.base.keys().enumerate() {
                buckets.add(key, i);
            }
            buckets
        });
        buckets
            .0
            .get(bucket)
            .into_iter()
            .flatten()
            .filter_map(|&i| self.base.get_index(i).map(|(key, _)| key))
            .filter(matches)
            .collect()
    }

    pub fn base_value(&self, key: &str) -> Option<Value> {
        self.base
            .get(key)
            .and_then(|json| serde_json::from_str(json).ok())
    }

    pub fn written_seq(&self) -> u64 {
        self.seq
            .saturating_sub(self.journal.as_ref().map_or(0, Vec::len) as u64)
    }

    pub(crate) fn see(&mut self, device: &str, at: Millis) {
        let known = self.seen.get(device).copied();
        if known.is_none_or(|k| at > k) {
            self.seen.insert(device.to_owned(), at);
        }
    }
}

pub fn covered(vv: &BTreeMap<String, u64>, origin: (&str, u64)) -> bool {
    vv.get(origin.0).copied().unwrap_or(0) >= origin.1
}

pub fn is_applied(state: &ScopeState, origin: (&str, u64)) -> bool {
    if covered(&state.vv, origin) {
        return true;
    }
    state
        .extra
        .get(origin.0)
        .is_some_and(|extra| extra.binary_search(&origin.1).is_ok())
}

pub fn mark_applied(state: &mut ScopeState, device: &str, seq: u64) {
    if covered(&state.vv, (device, seq)) {
        return;
    }
    let mut extra = state.extra.remove(device).unwrap_or_default();
    if let Err(at) = extra.binary_search(&seq) {
        extra.insert(at, seq);
    }
    let top = state.vv.get(device).copied().unwrap_or(0);
    advance_applied(state, device, top, extra);
}

fn contiguous(mut top: u64, extra: &[u64]) -> (u64, usize) {
    let mut taken = 0;
    while let Some(&next) = extra.get(taken)
        && top.checked_add(1) == Some(next)
    {
        top = next;
        taken += 1;
    }
    (top, taken)
}

fn advance_applied(state: &mut ScopeState, device: &str, top: u64, mut extra: Vec<u64>) {
    let (top, taken) = contiguous(top, &extra);
    state.vv.insert(device.to_owned(), top);
    if taken < extra.len() {
        extra.drain(..taken);
        state.extra.insert(device.to_owned(), extra);
    }
}

pub fn raise_applied(state: &mut ScopeState, device: &str, seq: u64) {
    if seq <= state.vv.get(device).copied().unwrap_or(0) {
        return;
    }
    let mut extra = state.extra.remove(device).unwrap_or_default();
    extra.retain(|s| *s > seq);
    advance_applied(state, device, seq, extra);
}

fn is_count(v: &Value) -> bool {
    count_of(v).is_some()
}

fn is_time(v: &Value) -> bool {
    v.as_f64().is_some_and(f64::is_finite)
}

fn has_value(o: &serde_json::Map<String, Value>) -> bool {
    o.contains_key("v")
}

fn is_op(v: &Value) -> bool {
    v.as_object().is_some_and(|o| {
        o.get("k").is_some_and(Value::is_string)
            && o.get("h").is_some_and(Value::is_string)
            && has_value(o)
    })
}

fn is_origin(v: &Value) -> bool {
    v.as_array()
        .is_some_and(|a| a.len() == 2 && a[0].is_string() && is_count(&a[1]))
}

fn is_record(v: &Value) -> bool {
    v.as_object().is_some_and(|o| {
        o.get("h").is_some_and(Value::is_string)
            && o.get("o").is_some_and(is_origin)
            && has_value(o)
    })
}

fn map_of(v: Option<&Value>, item: fn(&Value) -> bool) -> bool {
    v.and_then(Value::as_object)
        .is_some_and(|o| o.values().all(item))
}

fn origin_of(v: &Value) -> Origin {
    let list = v.as_array();
    let device = list
        .and_then(|l| l.first())
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let seq = list.and_then(|l| l.get(1)).and_then(count_of).unwrap_or(0);
    (device, seq)
}

fn millis_of(v: &Value) -> Millis {
    crate::json::as_millis(v).unwrap_or(0)
}

pub fn parse_sync_file(payload: &str) -> Option<SyncFile> {
    let file: Value = serde_json::from_str(payload).ok()?;
    let o = file.as_object()?;
    if o.get("v").and_then(Value::as_f64) != Some(1.0)
        || !o.get("device").is_some_and(Value::is_string)
        || !o.get("at").is_some_and(is_time)
    {
        return None;
    }
    let device = o["device"].as_str()?.to_owned();
    let at = millis_of(&o["at"]);
    match o.get("kind").and_then(Value::as_str) {
        Some("log") => {
            let seq = o.get("seq").and_then(count_of)?;
            let ops = o.get("ops")?.as_array()?;
            if !ops.iter().all(is_op) {
                return None;
            }
            let ops = ops
                .iter()
                .map(|op| Op {
                    k: op["k"].as_str().unwrap_or_default().to_owned(),
                    h: op["h"].as_str().unwrap_or_default().to_owned(),
                    v: op["v"].clone(),
                })
                .collect();
            Some(SyncFile::Log(LogFile {
                v: 1,
                kind: "log".into(),
                device,
                seq,
                at,
                ops,
            }))
        }
        Some("snapshot") => {
            if !map_of(o.get("vv"), is_count)
                || !map_of(o.get("seen"), is_time)
                || !map_of(o.get("records"), is_record)
            {
                return None;
            }
            let vv = o["vv"]
                .as_object()?
                .iter()
                .map(|(k, v)| (k.clone(), count_of(v).unwrap_or(0)))
                .collect();
            let seen = o["seen"]
                .as_object()?
                .iter()
                .map(|(k, v)| (k.clone(), millis_of(v)))
                .collect();
            let records = o["records"]
                .as_object()?
                .iter()
                .map(|(k, r)| {
                    (
                        k.clone(),
                        SyncRecord {
                            h: r["h"].as_str().unwrap_or_default().to_owned(),
                            v: r["v"].clone(),
                            o: origin_of(&r["o"]),
                        },
                    )
                })
                .collect();
            Some(SyncFile::Snapshot(SnapshotFile {
                v: 1,
                kind: "snapshot".into(),
                device,
                at,
                vv,
                seen,
                records,
            }))
        }
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub files: Vec<(String, String)>,
    pub pending: Vec<String>,
    pub damaged: Vec<(String, Millis)>,
    pub present: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TransportError {
    #[error(
        "The sync folder can’t be read. Check that it’s still there and that Ardia can open it."
    )]
    Unreadable(String),
    #[error("This device’s data is gone from the sync folder")]
    ChainMissing,
    #[error("{0}")]
    Failed(String),
    #[error("Sync was cancelled")]
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecoveryRead {
    Listing(Listing),
    TimedOut,
}

pub trait Transport {
    fn max_payload_bytes(&self) -> Option<usize> {
        None
    }

    fn count_oversized(&self, _: u64) {}

    fn write(&self, scope: &str, payload: &str) -> Result<String, TransportError>;
    fn read(&self, scope: &str, known: &[String]) -> Result<Listing, TransportError>;
    fn remove(&self, scope: &str, ids: &[String]) -> Result<(), TransportError>;

    fn read_known(
        &self,
        scope: &str,
        known: &IndexMap<String, FileMeta>,
    ) -> Result<Listing, TransportError> {
        let ids: Vec<String> = known.keys().cloned().collect();
        self.read(scope, &ids)
    }

    fn part_bytes(&self) -> u64 {
        PART_BYTES
    }

    fn removal_wait(&self, usual: Millis) -> Millis {
        usual
    }

    fn overview(&self, scope: &str, known: &[String]) -> Result<Overview, TransportError> {
        self.read(scope, known).map(Overview::whole)
    }

    fn overview_known(
        &self,
        scope: &str,
        known: &IndexMap<String, FileMeta>,
    ) -> Result<Overview, TransportError> {
        self.read_known(scope, known).map(Overview::whole)
    }

    fn read_files(
        &self,
        _scope: &str,
        _ids: &[String],
    ) -> Result<Vec<(String, String)>, TransportError> {
        Ok(Vec::new())
    }

    fn read_for_recovery_known(
        &self,
        scope: &str,
        known: &IndexMap<String, FileMeta>,
    ) -> Result<RecoveryRead, TransportError> {
        let ids: Vec<String> = known.keys().cloned().collect();
        self.read_for_recovery(scope, &ids)
    }

    fn write_before(
        &self,
        scope: &str,
        payload: &str,
        _not_after: Option<f64>,
    ) -> Result<Option<String>, TransportError> {
        self.write(scope, payload).map(Some)
    }

    fn read_for_recovery(
        &self,
        scope: &str,
        known: &[String],
    ) -> Result<RecoveryRead, TransportError> {
        self.read(scope, known).map(RecoveryRead::Listing)
    }
}

pub type KeyTest = Box<dyn Fn(&str) -> bool>;
pub type Settle = Box<dyn FnOnce(&HashSet<String>) + Send>;
pub type JsonOf = Box<dyn Fn(&str, &Value) -> Option<String>>;
pub type Expiry<'a> = &'a dyn Fn(&str, &Value, Millis) -> bool;
pub type WriteDeadline<'a> = &'a dyn Fn(&str, &Value) -> Option<f64>;
pub type OnOutgoingRecovery<'a> = dyn FnMut(&LogFile) + 'a;
pub type CheckpointOutgoing<'a> = dyn FnMut() -> Result<(), TransportError> + 'a;

pub struct Extraction {
    pub values: IndexMap<String, Value>,
    pub ignore: Option<KeyTest>,
    pub republish: Option<KeyTest>,
    pub keep_local: Option<KeyTest>,
    pub published: Option<Settle>,
    pub json: Option<JsonOf>,
    pub only_remove: Option<Vec<String>>,
    pub replaced: Option<KeyTest>,
}

pub struct ExtractContext<'a> {
    state: &'a ScopeState,
    overrides: Option<&'a super::apply_batches::Overrides>,
    pub single_apply: Option<&'a str>,
    queued: std::cell::OnceCell<HashSet<String>>,
    pub now: Millis,
}

impl<'a> ExtractContext<'a> {
    pub fn new(state: &'a ScopeState, now: Millis) -> Self {
        ExtractContext {
            state,
            overrides: None,
            single_apply: None,
            queued: std::cell::OnceCell::new(),
            now,
        }
    }

    pub fn with_overrides(
        state: &'a ScopeState,
        now: Millis,
        overrides: &'a super::apply_batches::Overrides,
    ) -> Self {
        let mut cx = ExtractContext::new(state, now);
        cx.overrides = Some(overrides);
        cx
    }

    pub fn base(&self, key: &str) -> Option<Value> {
        self.base_json(key)
            .and_then(|json| serde_json::from_str(json).ok())
    }

    pub fn base_json(&self, key: &str) -> Option<&str> {
        match self.overrides.and_then(|o| o.get(key)) {
            Some(json) => json.as_deref(),
            None => self.state.base.get(key).map(String::as_str),
        }
    }

    pub fn base_keys(&self, prefix: &str) -> Vec<String> {
        self.state.base_keys_with(prefix)
    }

    pub fn queued(&self, key: &str) -> bool {
        self.queued
            .get_or_init(|| {
                self.state
                    .outbox
                    .iter()
                    .chain(
                        self.state
                            .journal
                            .iter()
                            .flatten()
                            .flat_map(|f| f.ops.iter()),
                    )
                    .map(|op| op.k.clone())
                    .collect()
            })
            .contains(key)
    }

    pub fn known(&self, key: &str) -> bool {
        self.state.records.contains_key(key)
    }

    pub fn remote(&self, key: &str) -> Option<&Value> {
        self.state.records.get(key).map(|r| &r.v)
    }

    pub fn stamp(&self, key: &str) -> Option<&str> {
        self.state.records.get(key).map(|r| r.h.as_str())
    }

    pub fn state(&self) -> &ScopeState {
        self.state
    }

    pub fn has_pulled(&self) -> bool {
        self.state.runtime.has_pulled
    }

    pub fn has_overrides(&self) -> bool {
        self.overrides.is_some()
    }
}

pub trait Adapter {
    fn prefix(&self) -> &str;
    fn extract(&mut self, cx: &ExtractContext) -> Option<Extraction>;
    fn apply(
        &mut self,
        visible: &IndexMap<String, Value>,
        changed: &IndexSet<String>,
        records: &ApplyRecords,
    ) -> bool;
    fn accepts_single_upsert(&self) -> bool {
        false
    }
    fn apply_waits(&self) -> bool {
        false
    }

    fn edited_at(&self, _value: &Value) -> Option<Millis> {
        None
    }
    fn extracts_only_from(&self) -> Option<u64> {
        None
    }
    fn settles_from(&self, _cx: &ExtractContext) -> Option<String> {
        None
    }
    fn adopt_remote_on_join(&self) -> bool {
        false
    }
    fn publish_after_pull(&self) -> bool {
        false
    }
    fn session_backed(&self) -> bool {
        false
    }
    fn extract_uses_base(&self) -> bool {
        false
    }
    fn saves_whole(&self) -> bool {
        false
    }
}

pub type Persist<'a> = dyn FnMut(&[LogFile]) -> Result<(), TransportError> + 'a;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Durable {
    pub session_writes: u64,
    pub written_seq: u64,
}

pub type BeforeDurable<'a> = dyn FnMut(Durable) -> Result<(), TransportError> + 'a;

pub struct ScopeOptions<'a> {
    pub expired: Option<Expiry<'a>>,
    pub write_deadline: Option<WriteDeadline<'a>>,
    pub on_outgoing_recovery: Option<Box<OnOutgoingRecovery<'a>>>,
    pub checkpoint_outgoing: Option<Box<CheckpointOutgoing<'a>>>,
    pub tombstone_ttl: Millis,
    pub compact_after_files: usize,
    pub compact_after_logs: usize,
    pub compact_log_share: f64,
    pub compact_interval: Millis,
    pub snapshot_turn: Millis,
    pub prune_grace: Millis,
    pub damaged_give_up: Millis,
    pub persist: Option<Box<Persist<'a>>>,
    pub hold_apply: Option<&'a dyn Fn() -> bool>,
    pub persist_applying: Option<Box<super::apply_batches::PersistApplying<'a>>>,
    pub before_apply: Option<Box<dyn FnMut() + 'a>>,
    pub before_durable: Option<Box<BeforeDurable<'a>>>,
    pub launch: String,
    pub monotonic: fn() -> f64,
    pub through_sleep: &'a dyn Fn() -> Millis,
    pub native_save_ms: f64,
}

pub fn this_launch() -> &'static str {
    static LAUNCH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LAUNCH.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        format!(
            "{:x}-{:08x}",
            crate::now_ms(),
            (nanos as u64 ^ u64::from(std::process::id())) as u32
        )
    })
}

impl Default for ScopeOptions<'_> {
    fn default() -> Self {
        ScopeOptions {
            expired: None,
            write_deadline: None,
            on_outgoing_recovery: None,
            checkpoint_outgoing: None,
            tombstone_ttl: 45 * 86_400_000,
            compact_after_files: 40,
            compact_after_logs: 400,
            compact_log_share: 0.25,
            compact_interval: 10 * 60_000,
            snapshot_turn: turns::TURN,
            prune_grace: 60 * 60_000,
            damaged_give_up: 86_400_000,
            persist: None,
            hold_apply: None,
            persist_applying: None,
            before_apply: None,
            before_durable: None,
            launch: this_launch().to_owned(),
            monotonic: crate::clocks::steady_ms,
            through_sleep: &crate::clocks::through_sleep_ms,
            native_save_ms: super::apply_batches::NATIVE_SAVE_MS,
        }
    }
}

impl ScopeOptions<'_> {
    fn held(&self) -> bool {
        self.hold_apply.is_some_and(|held| held())
    }

    pub fn persist_applying_guarded(
        &mut self,
        state: &mut ScopeState,
        batch: &super::apply_batches::ApplyBatch,
    ) -> Result<(), TransportError> {
        let Some(persist) = self.persist_applying.as_mut() else {
            return Ok(());
        };
        mark_before_durable(state, self.before_durable.as_mut())?;
        persist(batch)
    }
}

pub fn start_rebase(state: &mut ScopeState, id: Option<String>) {
    state.rebase = Some(Vec::new());
    state.rebase_id = id;
}

pub fn rebasing(state: &ScopeState, adapter: &dyn Adapter) -> bool {
    adapter.session_backed()
        && state
            .rebase
            .as_ref()
            .is_some_and(|done| !done.iter().any(|p| p == adapter.prefix()))
}

fn session_base_writes_since_start(state: &mut ScopeState) -> u64 {
    let Some((prefixes, before)) = state.runtime.session_writes_at_start.clone() else {
        return 0;
    };
    prefixes
        .iter()
        .zip(before)
        .map(|(prefix, was)| state.base_writes_under(prefix).saturating_sub(was))
        .sum()
}

pub fn take_session_base_writes(state: &mut ScopeState) -> u64 {
    let writes = session_base_writes_since_start(state) + state.runtime.rebases_finished;
    if let Some((prefixes, _)) = state.runtime.session_writes_at_start.clone() {
        let now: Vec<u64> = prefixes
            .iter()
            .map(|prefix| state.base_writes_under(prefix))
            .collect();
        state.runtime.session_writes_at_start = Some((prefixes, now));
    }
    state.runtime.rebases_finished = 0;
    writes
}

fn publishes_late(state: &ScopeState, adapter: &dyn Adapter) -> bool {
    adapter.publish_after_pull() || rebasing(state, adapter)
}

fn note_rebased(state: &mut ScopeState, adapter: &dyn Adapter) {
    if !rebasing(state, adapter) {
        return;
    }
    let prefix = adapter.prefix().to_owned();
    let mut gone = state.base_keys_with(&prefix);
    gone.retain(|key| !state.records.contains_key(key));
    state.drop_bases(&gone);
    if let Some(done) = state.rebase.as_mut() {
        done.push(prefix);
    }
    state.runtime.rebases_finished += 1;
}

pub(crate) fn mark_before_durable(
    state: &mut ScopeState,
    hook: Option<&mut Box<BeforeDurable>>,
) -> Result<(), TransportError> {
    let Some(hook) = hook else { return Ok(()) };
    let session_writes = take_session_base_writes(state);
    hook(Durable {
        session_writes,
        written_seq: state.written_seq(),
    })
}

enum Merged {
    Kept,
    Unchanged,
    Refused(Millis),
}

fn merge_remote(
    state: &mut ScopeState,
    key: &str,
    record: SyncRecord,
    clock: &mut Clock,
) -> Merged {
    if !clock.accepts(&record.h) {
        state.runtime.stamps_refused += 1;
        return Merged::Refused(if is_hlc(&record.h) {
            hlc_wall(&record.h) - MOST_CLOCK_LEAD
        } else {
            Millis::MAX
        });
    }
    if merge_record(state, key, record, clock) {
        Merged::Kept
    } else {
        Merged::Unchanged
    }
}

fn record_order(a: &SyncRecord, b: &SyncRecord) -> std::cmp::Ordering {
    let stamp = if a.h.is_ascii() && b.h.is_ascii() {
        a.h.cmp(&b.h)
    } else {
        utf16_order(&a.h, &b.h)
    };
    stamp
        .then_with(|| a.v.is_null().cmp(&b.v.is_null()))
        .then_with(|| utf16_order(&a.o.0, &b.o.0))
        .then_with(|| a.o.1.cmp(&b.o.1))
}

pub fn keeps_record(current: Option<&SyncRecord>, incoming: &SyncRecord) -> bool {
    current.is_some_and(|known| record_order(known, incoming).is_ge())
}

fn merge_record(state: &mut ScopeState, key: &str, record: SyncRecord, clock: &mut Clock) -> bool {
    clock.observe(&record.h);
    if keeps_record(state.records.get(key), &record) {
        return false;
    }
    state.put_record(key, record);
    true
}

fn ingest_log(
    state: &mut ScopeState,
    file: &LogFile,
    clock: &mut Clock,
    changed: &mut IndexSet<String>,
) -> Option<Millis> {
    state.see(&file.device, file.at);
    if is_applied(state, (&file.device, file.seq)) {
        return None;
    }
    let mut retry = None;
    for op in &file.ops {
        let record = SyncRecord {
            h: op.h.clone(),
            v: op.v.clone(),
            o: (file.device.clone(), file.seq),
        };
        match merge_remote(state, &op.k, record, clock) {
            Merged::Kept => {
                changed.insert(op.k.clone());
            }
            Merged::Unchanged => {}
            Merged::Refused(at) => retry = Some(retry.unwrap_or(at).min(at)),
        }
    }
    if retry.is_none() {
        mark_applied(state, &file.device, file.seq);
    }
    retry
}

pub fn ingest_snapshot(
    state: &mut ScopeState,
    file: &SnapshotFile,
    clock: &mut Clock,
    changed: &mut IndexSet<String>,
) -> Option<Millis> {
    let mut retry = None;
    for (device, at) in &file.seen {
        state.see(device, *at);
    }
    state.see(&file.device, file.at);
    let mut held_below: BTreeMap<String, u64> = BTreeMap::new();
    for (key, record) in &file.records {
        if is_applied(state, (&record.o.0, record.o.1)) {
            continue;
        }
        match merge_remote(state, key, record.clone(), clock) {
            Merged::Kept => {
                changed.insert(key.clone());
            }
            Merged::Unchanged => {}
            Merged::Refused(at) => {
                retry = Some(retry.unwrap_or(at).min(at));
                let below = record.o.1.saturating_sub(1);
                let cap = held_below.entry(record.o.0.clone()).or_insert(below);
                *cap = (*cap).min(below);
            }
        }
    }
    let unsent: HashSet<_> = state
        .outbox
        .iter()
        .map(|op| (op.k.as_str(), op.h.as_str()))
        .collect();
    let gone: Vec<String> = state
        .records
        .iter()
        .filter(|(key, record)| {
            !unsent.contains(&(key.as_str(), record.h.as_str()))
                && state.skipped_oversized.get(*key) != Some(&record.h)
                && !file.records.contains_key(*key)
                && covered(&file.vv, (&record.o.0, record.o.1))
        })
        .map(|(key, _)| key.clone())
        .collect();
    state.drop_records(&gone);
    changed.extend(gone);
    for (device, seq) in &file.vv {
        let seq = held_below.get(device).map_or(*seq, |cap| (*seq).min(*cap));
        raise_applied(state, device, seq);
    }
    retry
}

struct Change {
    key: String,
    value: Value,
    json: String,
    replaced: bool,
}

struct Found {
    changes: Vec<Change>,
    settle: Option<Settle>,
    source: Option<u64>,
}

#[derive(Clone, Copy)]
struct Moment<'a> {
    now: Millis,
    waits_now: Millis,
    launch: super::apply_batches::Launch<'a>,
    monotonic: fn() -> f64,
    give_up: Millis,
}

fn changes_of(state: &mut ScopeState, adapter: &mut dyn Adapter, at: Moment) -> Option<Found> {
    let Moment {
        now,
        waits_now,
        launch,
        monotonic,
        give_up: damaged_give_up,
    } = at;
    if adapter.adopt_remote_on_join() && !state.joined {
        return None;
    }
    let adopting = rebasing(state, adapter);
    if adopting && holds_back(state, waits_now, damaged_give_up) {
        return Some(Found {
            changes: Vec::new(),
            settle: None,
            source: None,
        });
    }
    let prefix = adapter.prefix().to_owned();
    let source = adapter.extracts_only_from();
    if let Some(source) = source {
        let writes = state.base_writes_under(&prefix);
        if state.runtime.extracted.get(&prefix) == Some(&(source, writes, state.joined))
            && !super::apply_batches::refused::look_due(state, &prefix, launch)
        {
            return Some(Found {
                changes: Vec::new(),
                settle: None,
                source: None,
            });
        }
    }
    let inputs = state.inputs_of(adapter, now);
    if state.is_settled(&prefix, &inputs) {
        return Some(Found {
            changes: Vec::new(),
            settle: None,
            source: None,
        });
    }
    let first = {
        let mut cx = ExtractContext::new(state, now);
        if let Some((applied, key)) = &state.runtime.single_apply
            && *applied == prefix
            && state
                .applying
                .iter()
                .flatten()
                .all(|b| b.p != prefix || (b.l == launch.id && b.ok.is_some()))
        {
            cx.single_apply = Some(key);
        }
        adapter.extract(&cx)?
    };
    let extraction = if state.applying.is_some() {
        let uses_base = adapter.extract_uses_base();
        let saves_whole = adapter.saves_whole();
        let mut again = |state: &ScopeState, overrides: &super::apply_batches::Overrides| {
            let cx = ExtractContext::with_overrides(state, now, overrides);
            adapter.extract(&cx)
        };
        super::apply_batches::recover_batches(
            state,
            &prefix,
            first,
            &mut again,
            uses_base,
            saves_whole,
            launch.id,
        )?
    } else {
        first
    };
    let look = super::apply_batches::refused::Look {
        launch,
        ended: monotonic(),
    };
    super::apply_batches::refused::forget_refused(state, &prefix, &extraction, look);
    let unsettled = super::apply_batches::failed_targets(state, &prefix, launch.id);
    let Extraction {
        values,
        ignore,
        republish,
        keep_local,
        published,
        json,
        only_remove,
        replaced,
    } = extraction;
    let kept = |key: &str| keep_local.as_ref().is_some_and(|k| k(key));
    let mut changes = Vec::new();
    let deletable = state.deletable_keys(&prefix, adopting, &values, only_remove);
    for (key, value) in values {
        if value.is_null() {
            continue;
        }
        let text = json
            .as_ref()
            .and_then(|j| j(&key, &value))
            .unwrap_or_else(|| canonical(&value));
        if unsettled
            .as_ref()
            .is_some_and(|u| u.get(&key).is_some_and(|held| held.contains(&text)))
        {
            continue;
        }
        if adopting && state.records.contains_key(&key) && !kept(&key) {
            continue;
        }
        if state.base.get(&key) == Some(&text)
            && (!(republish.as_ref().is_some_and(|r| r(&key)) || (adopting && kept(&key)))
                || super::apply_batches::awaits_recovery(state, &key))
        {
            continue;
        }
        changes.push(Change {
            replaced: replaced.as_ref().is_some_and(|r| r(&key)),
            key,
            value,
            json: text,
        });
    }
    for key in deletable {
        if ignore.as_ref().is_some_and(|i| i(&key))
            || unsettled
                .as_ref()
                .is_some_and(|u| u.get(&key).is_some_and(|held| held.contains("null")))
        {
            continue;
        }
        changes.push(Change {
            replaced: replaced.as_ref().is_some_and(|r| r(&key)),
            key,
            value: Value::Null,
            json: "null".into(),
        });
    }
    if changes.is_empty() && state.inputs_of(adapter, now) == inputs {
        state.note_settled(&prefix, inputs);
    }
    Some(Found {
        changes,
        settle: published,
        source,
    })
}

const REPLACED_STAMP_AGE: Millis = 15 * 86_400_000;

fn stamp_of(
    state: &ScopeState,
    adapter: &dyn Adapter,
    clock: &mut Clock,
    change: &Change,
    now: Millis,
) -> Hlc {
    let known = state.records.get(&change.key);
    let oldest = if change.value.is_null() {
        now.saturating_sub(REPLACED_STAMP_AGE)
    } else {
        0
    };
    if change.replaced
        && let Some(after) = known.and_then(|record| clock.right_after(&record.h, oldest))
    {
        return after;
    }
    let edited = if known.is_none() && !change.value.is_null() {
        adapter.edited_at(&change.value)
    } else {
        None
    };
    match edited {
        Some(at) => clock.at(at),
        None => clock.tick(),
    }
}

type Stamps = HashMap<String, (String, Hlc)>;

fn candidate_stamps(
    state: &mut ScopeState,
    adapter: &mut dyn Adapter,
    clock: &mut Clock,
    at: Moment,
) -> Stamps {
    let Some(found) = changes_of(state, adapter, at) else {
        return Stamps::new();
    };
    found
        .changes
        .iter()
        .map(|change| {
            (
                change.key.clone(),
                (
                    change.json.clone(),
                    stamp_of(state, adapter, clock, change, at.now),
                ),
            )
        })
        .collect()
}

fn publish_adapter(
    state: &mut ScopeState,
    adapter: &mut dyn Adapter,
    clock: &mut Clock,
    device: &str,
    stamps: Option<&Stamps>,
    at: Moment,
) -> HashSet<String> {
    let mut published = HashSet::new();
    let Some(found) = changes_of(state, adapter, at) else {
        return published;
    };
    let mut unbased = Vec::new();
    for change in &found.changes {
        if change.value.is_null() {
            unbased.push(&change.key);
        } else {
            state.put_base(&change.key, change.json.clone());
        }
        let h = match stamps.and_then(|s| s.get(&change.key)) {
            Some((json, h)) if *json == change.json => h.clone(),
            _ => stamp_of(state, adapter, clock, change, at.now),
        };
        let record = SyncRecord {
            h: h.clone(),
            v: change.value.clone(),
            o: (device.to_owned(), state.seq + 1),
        };
        if keeps_record(state.records.get(&change.key), &record) {
            continue;
        }
        state.put_record(&change.key, record);
        state.outbox.push(Op {
            k: change.key.clone(),
            h,
            v: change.value.clone(),
        });
        published.insert(change.key.clone());
    }
    state.drop_bases(&unbased);
    if let Some(source) = found.source {
        let prefix = adapter.prefix().to_owned();
        let writes = state.base_writes_under(&prefix);
        let joined = state.joined;
        state
            .runtime
            .extracted
            .insert(prefix, (source, writes, joined));
    }
    if let Some(settle) = found.settle
        && !published.is_empty()
    {
        let keys = published.clone();
        state
            .runtime
            .settling
            .get_mut()
            .push(Box::new(move || settle(&keys)));
    }
    published
}

pub(crate) fn settle_durable(state: &mut ScopeState) {
    for settle in std::mem::take(state.runtime.settling.get_mut()) {
        settle();
    }
}

pub fn restore_journal(
    state: &mut ScopeState,
    batches: &[LogFile],
    clock: &mut Clock,
    written: u64,
) {
    let mut sorted: Vec<&LogFile> = batches.iter().collect();
    sorted.sort_by_key(|f| f.seq);
    for file in sorted {
        if file.seq <= state.seq {
            continue;
        }
        if !state.outbox.is_empty() {
            let replayed: HashMap<_, _> = file
                .ops
                .iter()
                .map(|op| (op.k.as_str(), op.h.as_str()))
                .collect();
            state.outbox.retain(|op| {
                replayed
                    .get(op.k.as_str())
                    .is_none_or(|stamp| *stamp < op.h.as_str())
            });
        }
        for op in &file.ops {
            let restored = SyncRecord {
                h: op.h.clone(),
                v: op.v.clone(),
                o: (file.device.clone(), file.seq),
            };
            clock.observe(&restored.h);
            if state
                .records
                .get(&op.k)
                .is_some_and(|known| record_order(known, &restored).is_gt())
            {
                continue;
            }
            state.put_record(&op.k, restored);
            if op.v.is_null() {
                state.drop_base(&op.k);
            } else {
                state.put_base(&op.k, canonical(&op.v));
            }
        }
        state.seq = file.seq;
        if file.seq <= written {
            mark_applied(state, &file.device, file.seq);
        } else {
            state
                .journal
                .get_or_insert_with(Vec::new)
                .push(file.clone());
        }
    }
    state.seq = state.seq.max(written);
}

fn ingest(
    state: &mut ScopeState,
    id: &str,
    file: &SyncFile,
    bytes: u64,
    clock: &mut Clock,
    changed: &mut IndexSet<String>,
) {
    let (retry, meta) = match file {
        SyncFile::Snapshot(snapshot) => (
            ingest_snapshot(state, snapshot, clock, changed),
            FileMeta {
                d: snapshot.device.clone(),
                k: FileKind::Snapshot,
                s: None,
                vv: Some(snapshot.vv.clone()),
                at: snapshot.at,
                b: Some(bytes),
            },
        ),
        SyncFile::Log(log) => (
            ingest_log(state, log, clock, changed),
            FileMeta {
                d: log.device.clone(),
                k: FileKind::Log,
                s: Some(log.seq),
                vv: None,
                at: log.at,
                b: Some(bytes),
            },
        ),
    };
    if let Some(at) = retry {
        state.files.shift_remove(id);
        state.runtime.retry_at.insert(id.to_owned(), at);
    } else {
        state.files.insert(id.to_owned(), meta);
    }
}

pub fn pull(
    state: &mut ScopeState,
    transport: &dyn Transport,
    scope: &str,
    clock: &mut Clock,
    now: Millis,
    options: &ScopeOptions,
) -> Result<IndexSet<String>, TransportError> {
    let bounded = transport.max_payload_bytes().is_some();
    let known = |f: &FileMeta| {
        f.k != FileKind::Bad || bounded && (0..300_000).contains(&now.saturating_sub(f.at))
    };
    state.runtime.retry_at.retain(|_, at| now < *at);
    let overview = interrupted::look(state, transport, scope, &known)?;
    let parts::Merged {
        changed,
        read,
        unreadable,
        pending,
        present,
    } = interrupted::merge_or_undo(state, clock, transport, scope, overview, options)?;
    state.forget_found_files(&read, options);
    state.files.retain(|id, _| present.contains(id));
    state.runtime.retry_at.retain(|id, _| present.contains(id));
    let waits_now = state.runtime.clock.now(now, (options.through_sleep)());
    note_file_health(
        state,
        &read,
        &unreadable,
        &pending,
        &present,
        waits_now,
        options.damaged_give_up,
    );
    state.pending += state
        .runtime
        .retry_at
        .values()
        .filter(|&&at| at != Millis::MAX)
        .count() as u64;
    if bounded {
        for id in unreadable {
            if let Some(file) = state.files.get_mut(&id).filter(|f| f.k == FileKind::Bad) {
                file.at = now;
            }
        }
    }
    Ok(changed)
}

fn dominates(vv: &BTreeMap<String, u64>, other: &BTreeMap<String, u64>) -> bool {
    other
        .iter()
        .all(|(d, s)| vv.get(d).copied().unwrap_or(0) >= *s)
}

pub fn newest_snapshot<'a>(
    files: &'a IndexMap<String, FileMeta>,
    device: Option<&str>,
) -> Option<(&'a String, &'a FileMeta)> {
    let mut newest: Option<(&String, &FileMeta)> = None;
    for (id, f) in files {
        if f.k == FileKind::Snapshot
            && device.is_none_or(|d| f.d == d)
            && newest.is_none_or(|(_, n)| f.at > n.at)
        {
            newest = Some((id, f));
        }
    }
    newest
}

pub fn retired_by(
    files: &IndexMap<String, FileMeta>,
    snapshot_id: &str,
    vv: &BTreeMap<String, u64>,
    now: Millis,
    prune_grace: Millis,
) -> Vec<String> {
    files
        .iter()
        .filter(|(id, f)| {
            if id.as_str() == snapshot_id || now.saturating_sub(f.at) < prune_grace {
                return false;
            }
            match f.k {
                FileKind::Log => covered(vv, (&f.d, f.s.unwrap_or(u64::MAX))),
                FileKind::Snapshot => dominates(vv, f.vv.as_ref().unwrap_or(&BTreeMap::new())),
                FileKind::Bad => false,
            }
        })
        .map(|(id, _)| id.clone())
        .collect()
}

fn prune(
    state: &mut ScopeState,
    transport: &dyn Transport,
    scope: &str,
    ids: Vec<String>,
) -> Result<(), TransportError> {
    if ids.is_empty() {
        return Ok(());
    }
    transport.remove(scope, &ids)?;
    for id in ids {
        state.files.shift_remove(&id);
    }
    Ok(())
}

pub fn compaction_due(state: &ScopeState, now: Millis, options: &ScopeOptions) -> bool {
    let latest = newest_snapshot(&state.files, None);
    if now.saturating_sub(state.snapshot_at.max(latest.map_or(0, |(_, f)| f.at)))
        < options.compact_interval
    {
        return false;
    }
    let empty = BTreeMap::new();
    let base = latest.and_then(|(_, f)| f.vv.as_ref()).unwrap_or(&empty);
    let mut logs = 0usize;
    let mut log_bytes = 0u64;
    for f in state.files.values() {
        let seq = f.s.unwrap_or(u64::MAX);
        if f.k != FileKind::Log || covered(base, (&f.d, seq)) || !covered(&state.vv, (&f.d, seq)) {
            continue;
        }
        logs += 1;
        log_bytes += f.b.unwrap_or(0);
    }
    if logs <= options.compact_after_files {
        return false;
    }
    logs >= options.compact_after_logs
        || log_bytes as f64
            >= options.compact_log_share * latest.and_then(|(_, f)| f.b).unwrap_or(0) as f64
}

fn drop_tombstone(now: Millis, wall: Millis, ttl: Millis) -> bool {
    now.saturating_sub(wall) > ttl || wall.saturating_sub(now) > MOST_CLOCK_LEAD
}

pub fn compact(
    state: &mut ScopeState,
    transport: &dyn Transport,
    scope: &str,
    device: &str,
    now: Millis,
    options: &mut ScopeOptions,
    force: bool,
) -> Result<bool, TransportError> {
    if !force && !state.may_write_snapshot(device, now, options) {
        let wait = transport.removal_wait(options.prune_grace);
        let ids = superseded::files(&state.files, now, wait);
        let _ = prune(state, transport, scope, ids);
        return Ok(false);
    }
    flush(state, transport, scope, device, &|| now, options)?;
    if !state.skipped_oversized.is_empty() {
        return Ok(false);
    }
    let ttl = if state.extra.is_empty() {
        options.tombstone_ttl
    } else {
        options.tombstone_ttl.saturating_mul(2)
    };
    let mut records = IndexMap::new();
    let mut dropped = Vec::new();
    for (key, record) in &state.records {
        let drop = if record.v.is_null() {
            let wall = hlc_wall(&record.h);
            drop_tombstone(now, wall, ttl)
        } else {
            options
                .expired
                .is_some_and(|expired| expired(key, &record.v, now))
                || options
                    .write_deadline
                    .and_then(|deadline| deadline(key, &record.v))
                    .is_some_and(|deadline| deadline <= as_float(now))
        };
        if drop {
            dropped.push((key.clone(), record.h.clone()));
        } else {
            records.insert(key.clone(), record.clone());
        }
    }
    let vv = state.vv.clone();
    let file = SnapshotFile {
        v: 1,
        kind: "snapshot".into(),
        device: device.to_owned(),
        at: now,
        vv: vv.clone(),
        seen: state.seen.clone(),
        records,
    };
    let payload = snapshot_payload(&file);
    if transport
        .max_payload_bytes()
        .is_some_and(|limit| !state.outbox.is_empty() || payload.len() > limit)
    {
        return Ok(false);
    }
    let id = transport.write(scope, &payload)?;
    dropped.retain(|(key, h)| state.records.get(key).is_some_and(|record| record.h == *h));
    let dropped: Vec<String> = dropped.into_iter().map(|(key, _)| key).collect();
    state.drop_records(&dropped);
    state.files.insert(
        id.clone(),
        FileMeta {
            d: device.to_owned(),
            k: FileKind::Snapshot,
            s: None,
            vv: Some(vv.clone()),
            at: now,
            b: Some(utf16_len(&payload)),
        },
    );
    state.snapshot_at = now;
    let wait = transport.removal_wait(options.prune_grace);
    let ids = retired_by(&state.files, &id, &vv, now, wait);
    prune(state, transport, scope, ids)?;
    Ok(true)
}

fn apply_adapter(
    state: &mut ScopeState,
    adapter: &mut dyn Adapter,
    keys: &mut IndexSet<String>,
    now: Millis,
    horizon: Millis,
    held: &dyn Fn() -> bool,
    deferred: &mut HashSet<String>,
) -> bool {
    let prefix = adapter.prefix().to_owned();
    let mine: IndexSet<String> = keys
        .iter()
        .filter(|k| k.starts_with(&prefix))
        .cloned()
        .collect();
    if mine.is_empty() {
        return true;
    }
    let single = mine.len() == 1 && adapter.accepts_single_upsert();
    let view = if single
        && let Some(key) = mine.first()
        && let Some(record) = state.records.get(key)
        && !record.v.is_null()
    {
        IndexMap::from([(key.clone(), record.v.clone())])
    } else {
        state.visible(&prefix)
    };
    let joined_now = state.joined;
    let apply_as = state.apply_as.get_or_insert_with(IndexMap::new);
    let mode = apply_as
        .entry(prefix.clone())
        .or_insert_with(|| {
            if joined_now {
                "joined".into()
            } else {
                "joining".into()
            }
        })
        .clone();
    let rebasing_now = rebasing(state, adapter);
    let (ok, landed, deferred_here, settled_as, local_metadata) = if held() {
        (
            false,
            HashSet::new(),
            HashSet::new(),
            HashMap::new(),
            Fields::new(),
        )
    } else {
        let mut records = ApplyRecords::new(state, now, horizon, mode == "joined", held);
        records.rebasing = rebasing_now;
        let ok = adapter.apply(&view, &mine, &records);
        let landed = records.landed.borrow().clone();
        (
            ok,
            landed,
            records.deferred_keys(),
            records.settled_values(),
            records.local_metadata.into_inner(),
        )
    };
    for (field, value) in local_metadata {
        if value.is_null() {
            state.other.shift_remove(&field);
        } else {
            state.other.insert(field, value);
        }
    }
    for key in deferred_here {
        if mine.contains(&key) {
            deferred.insert(key);
        }
    }
    let changing: HashSet<String> = mine
        .iter()
        .filter(|key| {
            state.base.get(*key).map(String::as_str).unwrap_or("null")
                != view.get(*key).map_or_else(|| "null".to_owned(), canonical)
        })
        .cloned()
        .collect();
    if !ok || held() {
        let mut settled: Vec<String> = Vec::new();
        settled.extend(landed.into_iter().filter(|key| mine.contains(key)));
        let mut unbased = Vec::new();
        for key in &settled {
            match view.get(key) {
                Some(value) => state.put_base(key, canonical(value)),
                None => unbased.push(key),
            }
        }
        state.drop_bases(&unbased);
        let landed: HashSet<&String> = settled.iter().collect();
        keys.retain(|key| !landed.contains(key));
        super::apply_batches::count_reapplied(state, &settled, deferred, &changing);
        return false;
    }
    if let Some(apply_as) = state.apply_as.as_mut() {
        apply_as.insert(prefix.clone(), "joined".into());
    }
    let mut unbased = Vec::new();
    for key in &mine {
        if deferred.contains(key) {
            continue;
        }
        let settled = match settled_as.get(key) {
            Some(local) => local.as_ref(),
            None => view.get(key),
        };
        match settled {
            Some(value) => {
                state.put_base(key, canonical(value));
                if single && changing.contains(key) {
                    state.runtime.single_apply = Some((prefix.clone(), key.clone()));
                }
            }
            None => unbased.push(key),
        }
    }
    state.drop_bases(&unbased);
    let all: Vec<String> = mine.iter().cloned().collect();
    super::apply_batches::count_reapplied(state, &all, deferred, &changing);
    true
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CycleResult {
    pub published: usize,
    pub changed: usize,
    pub pending: u64,
    pub compacted: bool,
    pub snapshot_bytes: u64,
    pub reapplied: u64,
    pub session_base_writes: u64,
    pub stamps_refused: u64,
    pub steps_dropped: u64,
    pub applies_waited: u64,
}

pub struct SyncScopeArgs<'a, 'b> {
    pub scope: &'a str,
    pub state: &'a mut ScopeState,
    pub transport: &'a dyn Transport,
    pub adapters: &'a mut [Box<dyn Adapter + 'b>],
    pub clock: &'a mut Clock,
    pub device: &'a str,
    pub now: &'a dyn Fn() -> Millis,
    pub options: ScopeOptions<'a>,
}

pub fn sync_scope(args: SyncScopeArgs) -> Result<CycleResult, TransportError> {
    struct Indexed<'a>(&'a mut ScopeState);
    // TRUSTED: dropping the guard only clears the cycle's base index cache, which no verified code reads.
    impl Drop for Indexed<'_> {
        fn drop(&mut self) {
            self.0.runtime.base_index = None;
        }
    }
    let indexed = Indexed(args.state);
    let state = &mut *indexed.0;
    state.runtime.base_index = Some(OnceLock::new());
    sync_cycle(SyncScopeArgs { state, ..args })
}

fn sync_cycle(args: SyncScopeArgs) -> Result<CycleResult, TransportError> {
    let SyncScopeArgs {
        scope,
        state,
        transport,
        adapters,
        clock,
        device,
        now,
        mut options,
    } = args;
    let launch = options.launch.clone();
    let started = super::apply_batches::Launch {
        id: &launch,
        monotonic: (options.monotonic)(),
        native_save_ms: options.native_save_ms,
    };
    super::apply_batches::start_applying(state, now(), started);
    super::apply_batches::settle_owed_retirements(state, &mut options);
    let give_up = options.damaged_give_up;
    let monotonic = options.monotonic;
    let through_sleep = options.through_sleep;
    let clock_watch = state.follow_clock(now(), through_sleep());
    let waits_now = || clock_watch.now(now(), through_sleep());
    let moment = |now: Millis| Moment {
        now,
        waits_now: waits_now(),
        launch: started,
        monotonic,
        give_up,
    };
    let session_prefixes: Vec<String> = adapters
        .iter()
        .filter(|a| a.session_backed())
        .map(|a| a.prefix().to_owned())
        .collect();
    let before: Vec<u64> = session_prefixes
        .iter()
        .map(|prefix| state.base_writes_under(prefix))
        .collect();
    state.runtime.session_writes_at_start = Some((session_prefixes, before));
    let mut published = 0usize;
    state.runtime.has_pulled = false;
    let mut stamps: HashMap<usize, Stamps> = HashMap::new();
    for (i, adapter) in adapters.iter_mut().enumerate() {
        if publishes_late(state, adapter.as_ref()) {
            stamps.insert(
                i,
                candidate_stamps(state, adapter.as_mut(), clock, moment(now())),
            );
        } else {
            published +=
                publish_adapter(state, adapter.as_mut(), clock, device, None, moment(now())).len();
        }
    }
    flush(state, transport, scope, device, now, &mut options)?;
    let changed = pull(state, transport, scope, clock, now(), &options)?;
    state.runtime.has_pulled = true;
    let held = holds_back(state, waits_now(), options.damaged_give_up);
    let mut keys: IndexSet<String> = state
        .unapplied
        .iter()
        .cloned()
        .chain(changed.iter().cloned())
        .collect();
    if !held {
        for adapter in adapters.iter() {
            if rebasing(state, adapter.as_ref()) {
                let prefix = adapter.prefix();
                keys.extend(
                    state
                        .records
                        .keys()
                        .filter(|k| k.starts_with(prefix))
                        .cloned(),
                );
            }
        }
    }
    let mut unapplied: Vec<String> = Vec::new();
    let mut held_apply = state.waits_for_lost_files();
    let mut journal_failed = false;
    let mut waited_this_cycle = false;
    let hold = |options: &ScopeOptions| options.held();
    for (i, adapter) in adapters.iter_mut().enumerate() {
        let late = if publishes_late(state, adapter.as_ref()) && held {
            HashSet::new()
        } else {
            publish_adapter(
                state,
                adapter.as_mut(),
                clock,
                device,
                stamps.get(&i),
                moment(now()),
            )
        };
        published += late.len();
        for key in &late {
            keys.shift_remove(key);
        }
        let prefix = adapter.prefix().to_owned();
        for key in state.unapplied.clone() {
            if key.starts_with(&prefix) && !late.contains(&key) {
                keys.insert(key);
            }
        }
        held_apply = held_apply || hold(&options);
        let rebase_waits = held && rebasing(state, adapter.as_ref());
        let mut deferred = HashSet::new();
        let has_mine = keys.iter().any(|k| k.starts_with(&prefix));
        let adapter_waits = !held_apply && !rebase_waits && has_mine && adapter.apply_waits();
        if adapter_waits {
            waited_this_cycle = true;
            let joined_now = state.joined;
            state
                .apply_as
                .get_or_insert_with(IndexMap::new)
                .entry(prefix.clone())
                .or_insert_with(|| {
                    if joined_now {
                        "joined".into()
                    } else {
                        "joining".into()
                    }
                });
        }
        let ahead = if held_apply || rebase_waits || adapter_waits {
            super::apply_batches::WriteAhead::none()
        } else {
            let pending: Vec<String> = keys.iter().cloned().collect();
            super::apply_batches::write_ahead(
                state,
                &prefix,
                &pending,
                now(),
                &launch,
                &mut options,
            )
        };
        let cancelled = (ahead.batch.is_some() || (!ahead.failed && !ahead.held.is_empty())) && {
            if ahead.batch.is_none()
                && let Some(before) = options.before_apply.as_mut()
            {
                before();
            }
            let raced = publish_adapter(
                state,
                adapter.as_mut(),
                clock,
                device,
                stamps.get(&i),
                moment(now()),
            );
            published += raced.len();
            for key in &raced {
                keys.shift_remove(key);
            }
            super::apply_batches::cancel_if_raced(state, ahead.batch, &raced, &mut options)
        };
        journal_failed = journal_failed || ahead.failed;
        held_apply = held_apply || ahead.failed;
        let held_fn = || options.held();
        let applied = !held_apply
            && !rebase_waits
            && !cancelled
            && !adapter_waits
            && apply_adapter(
                state,
                adapter.as_mut(),
                &mut keys,
                now(),
                options.tombstone_ttl.saturating_mul(2),
                &held_fn,
                &mut deferred,
            );
        let done_at = (options.monotonic)();
        super::apply_batches::finish_batch_with_deferred(
            state,
            ahead.batch,
            applied,
            &deferred,
            done_at,
        );
        super::apply_batches::refused::retried(state, &ahead.held);
        super::apply_batches::finish_held(state, &ahead.held, applied, &keys, &deferred, done_at);
        if applied && deferred.is_empty() && !held {
            note_rebased(state, adapter.as_ref());
        }
        held_apply = held_apply || hold(&options);
        if !applied {
            unapplied.extend(keys.iter().filter(|k| k.starts_with(&prefix)).cloned());
        } else {
            unapplied.extend(keys.iter().filter(|k| deferred.contains(*k)).cloned());
        }
    }
    if waited_this_cycle {
        state.runtime.applies_waited += 1;
    }
    let prefixes: Vec<String> = adapters.iter().map(|a| a.prefix().to_owned()).collect();
    unapplied.extend(
        keys.iter()
            .filter(|k| !prefixes.iter().any(|p| k.starts_with(p.as_str())))
            .cloned(),
    );
    let mut seen_unapplied = HashSet::new();
    unapplied.retain(|k| seen_unapplied.insert(k.clone()));
    state.unapplied = unapplied;
    let awaiting = state.await_remote == Some(true);
    if awaiting {
        let at = waits_now();
        state.await_since = Some(state.await_since.map_or(at, |since| since.min(at)));
    }
    let waited_out = awaiting
        && state
            .await_since
            .is_some_and(|since| waits_now() - since > options.damaged_give_up);
    if !held_apply && (!awaiting || waited_out || (!held && state.seen.keys().any(|d| d != device)))
    {
        state.joined = true;
        state.await_remote = None;
        state.await_since = None;
    }
    state.follow_clock(now(), through_sleep());
    flush(state, transport, scope, device, now, &mut options)?;
    if journal_failed {
        return Err(TransportError::Failed(
            "couldn't journal what this cycle was about to apply".to_owned(),
        ));
    }
    let compacted = compact(state, transport, scope, device, now(), &mut options, false)?;
    let snapshot_bytes = if compacted {
        newest_snapshot(&state.files, Some(device))
            .and_then(|(_, f)| f.b)
            .unwrap_or(0)
    } else {
        0
    };
    Ok(CycleResult {
        published,
        changed: changed.len(),
        pending: state.pending,
        compacted,
        snapshot_bytes,
        reapplied: super::apply_batches::take_reapplied(state),
        session_base_writes: session_base_writes_since_start(state),
        stamps_refused: std::mem::take(&mut state.runtime.stamps_refused),
        steps_dropped: super::apply_batches::take_steps_dropped(state),
        applies_waited: std::mem::take(&mut state.runtime.applies_waited),
    })
}

#[cfg(test)]
mod rest_value_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rest_value_matches_full_serialization_without_records_base_or_applying() {
        let mut state = ScopeState::default();
        state.put_record(
            "t:1",
            SyncRecord {
                h: "000000000000100:0000:dev-a".into(),
                v: json!({"url": "https://example.com", "title": "Example"}),
                o: ("dev-a".into(), 1),
            },
        );
        state.put_base("t:1", "{\"url\":\"https://example.com\"}".into());
        state.unapplied.push("t:2".into());
        state.vv.insert("dev-a".into(), 7);
        state.extra.insert("dev-b".into(), vec![9, 11]);
        state.files.insert(
            "s-1".into(),
            FileMeta {
                d: "dev-a".into(),
                k: FileKind::Snapshot,
                s: Some(1),
                vv: None,
                at: 200,
                b: Some(256),
            },
        );
        state.damaged.insert("bad".into(), 300);
        state
            .pending_since
            .get_or_insert_with(IndexMap::new)
            .insert("p".into(), 400);
        state.seq = 42;
        state.seen.insert("dev-a".into(), 500);
        state.joined = true;
        state.await_remote = Some(false);
        state.await_since = Some(600);
        state.rebase = Some(vec!["t:".into()]);
        state.rebase_id = Some("r-1".into());
        state.apply_as = Some(IndexMap::from([("t:".into(), "a".into())]));
        state.applying = Some(vec![crate::apply_batches::ApplyBatch {
            id: 3,
            p: "t:".into(),
            l: "launch-1".into(),
            at: 700,
            done: None,
            r: None,
            f: None,
            ok: None,
            cut: None,
            k: IndexMap::from([("t:1".into(), (None, Some("1".into())))]),
            settled: HashSet::new(),
            superseded: HashSet::new(),
            elsewhere: Default::default(),
        }]);
        state.snapshot_at = 800;
        state.pending = 2;
        state.other.insert("scopeGen".into(), json!("gen-1"));

        let mut expected = state.to_value();
        if let Value::Object(map) = &mut expected {
            map.shift_remove("records");
            map.shift_remove("base");
            map.shift_remove("applying");
            crate::apply_batches::rest_with_applying(&state, map);
        }
        assert_eq!(state.rest_value(), expected);
        let plain = ScopeState::default();
        assert!(plain.same_rest(&ScopeState::default()));
        assert!(!plain.same_rest(&state));
        assert!(state.same_rest(&state));
        let mut diff = plain.clone();
        diff.seq = 1;
        assert!(!plain.same_rest(&diff));
        let flattened = ScopeState {
            other: state.rest_value().as_object().unwrap().clone(),
            ..ScopeState::default()
        };
        assert!(state.same_rest(&flattened));
    }

    #[test]
    fn payloads_preserve_v1_field_order_and_js_numbers() {
        let op = Op {
            k: "é\n".into(),
            h: "\"".into(),
            v: json!({"z": [1.0, 1e-7], "a": true}),
        };
        let log = LogFile {
            v: 1,
            kind: "log".into(),
            device: "a\\".into(),
            seq: 4,
            at: -3,
            ops: vec![
                op.clone(),
                Op {
                    k: "".into(),
                    h: "h".into(),
                    v: Value::Null,
                },
            ],
        };
        assert_eq!(
            log_payload(&log),
            r#"{"v":1,"kind":"log","device":"a\\","seq":4,"at":-3,"ops":[{"k":"é\n","h":"\"","v":{"z":[1,1e-7],"a":true}},{"k":"","h":"h","v":null}]}"#
        );
        let snapshot = SnapshotFile {
            v: 1,
            kind: "snapshot".into(),
            device: log.device,
            at: -3,
            vv: BTreeMap::from([("d\t".into(), u64::MAX)]),
            seen: BTreeMap::from([("b".into(), 7), ("a".into(), -1)]),
            records: IndexMap::from([(op.k, record(op.h, op.v))]),
        };
        assert_eq!(
            snapshot_payload(&snapshot),
            r#"{"v":1,"kind":"snapshot","device":"a\\","at":-3,"vv":{"d\t":18446744073709551615},"seen":{"a":-1,"b":7},"records":{"é\n":{"h":"\"","v":{"z":[1,1e-7],"a":true},"o":["peer",1]}}}"#
        );
    }

    #[test]
    fn base_index_tracks_shifted_and_appended_keys_only_during_a_cycle() {
        let mut state = ScopeState::default();
        state.base.insert("h:0".into(), "1".into());
        state.base.insert("pin:g:1".into(), "1".into());
        state.runtime.base_index = Some(OnceLock::new());
        assert_eq!(state.base_keys_with("pin:"), ["pin:g:1"]);
        state.put_base("pin:t:2", "2".into());
        assert_eq!(state.base_keys_with("pin:t:"), ["pin:t:2"]);
        state.drop_base("h:0");
        assert_eq!(state.base_keys_with("pin:"), ["pin:g:1", "pin:t:2"]);
        state.runtime.base_index = None;
        state.base.shift_remove("pin:g:1");
        state.base.insert("h:3".into(), "3".into());
        state.runtime.base_keys.forget_all();
        assert_eq!(state.base_keys_with("pin:"), ["pin:t:2"]);
        assert_eq!(state.base_keys_with("h:"), ["h:3"]);
    }

    struct FailingWriteTransport;

    impl Transport for FailingWriteTransport {
        fn write(&self, _scope: &str, _payload: &str) -> Result<String, TransportError> {
            Err(TransportError::Failed("disk full".into()))
        }

        fn read(&self, _scope: &str, _known: &[String]) -> Result<Listing, TransportError> {
            Ok(Listing {
                files: Vec::new(),
                pending: Vec::new(),
                damaged: Vec::new(),
                present: Vec::new(),
            })
        }

        fn remove(&self, _scope: &str, _ids: &[String]) -> Result<(), TransportError> {
            Ok(())
        }
    }

    #[test]
    fn failed_snapshot_write_during_compact_keeps_expired_tombstones() {
        let mut state = ScopeState::default();
        let old = 1_000_000;
        let now = old + 40 * 86_400_000;
        state.put_record(
            "t:dead",
            SyncRecord {
                h: format!("{old:015}:0000:dev-a"),
                v: Value::Null,
                o: ("dev-a".into(), 1),
            },
        );
        let mut options = ScopeOptions::default();
        let result = compact(
            &mut state,
            &FailingWriteTransport,
            "s",
            "dev-a",
            now,
            &mut options,
            true,
        );
        assert!(result.is_err());
        assert!(state.records.get("t:dead").is_some_and(|r| r.v.is_null()));
    }

    struct KeepingTransport;

    impl Transport for KeepingTransport {
        fn write(&self, _scope: &str, _payload: &str) -> Result<String, TransportError> {
            Ok("saaaaaaaaaaaaaaaaaaaaaaaaa".into())
        }

        fn read(&self, _scope: &str, _known: &[String]) -> Result<Listing, TransportError> {
            Ok(Listing {
                files: Vec::new(),
                pending: Vec::new(),
                damaged: Vec::new(),
                present: Vec::new(),
            })
        }

        fn remove(&self, _scope: &str, _ids: &[String]) -> Result<(), TransportError> {
            Ok(())
        }
    }

    const NOW: Millis = 1_790_000_000_000;

    fn record(h: String, v: Value) -> SyncRecord {
        SyncRecord {
            h,
            v,
            o: ("peer".into(), 1),
        }
    }

    #[test]
    fn a_remote_stamp_far_ahead_of_this_clock_is_refused() {
        let mut state = ScopeState::default();
        let mut clock = Clock::with_now("me", None, || NOW);
        let ahead = crate::hlc::format_hlc(NOW + 31 * 86_400_000, 0, "peer");
        assert!(matches!(
            merge_remote(&mut state, "k", record(ahead, Value::from(1)), &mut clock),
            Merged::Refused(_)
        ));
        assert!(state.records.get("k").is_none());
        let near = crate::hlc::format_hlc(NOW + 60_000, 0, "peer");
        assert!(matches!(
            merge_remote(&mut state, "k", record(near, Value::from(2)), &mut clock),
            Merged::Kept
        ));
    }

    #[test]
    fn compaction_drops_a_tombstone_stamped_beyond_the_lead() {
        let mut state = ScopeState::default();
        state.put_record(
            "t:future",
            record(
                crate::hlc::format_hlc(NOW + 365 * 86_400_000, 0, "peer"),
                Value::Null,
            ),
        );
        state.put_record(
            "t:fresh",
            record(
                crate::hlc::format_hlc(NOW - 86_400_000, 0, "peer"),
                Value::Null,
            ),
        );
        let mut options = ScopeOptions::default();
        compact(
            &mut state,
            &KeepingTransport,
            "s",
            "me",
            NOW,
            &mut options,
            true,
        )
        .unwrap();
        assert!(state.records.get("t:future").is_none());
        assert!(state.records.get("t:fresh").is_some());
    }
}

#[cfg(test)]
mod verification;

#[cfg(kani)]
mod proofs;
