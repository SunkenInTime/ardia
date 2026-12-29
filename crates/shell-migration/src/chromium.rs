use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use serde_json::{json, Map, Value};

use crate::fsafe::{self, Dir, Entry, Fetched, Opened, Root};
use crate::migrate::{
    check_layout, overlapping, read_report, source_root, valid_run, Faults, Layout, Locking,
    MigrationLock, Outcome, Sealer,
};
use crate::names::{self, Direction};

pub const REPORT_VERSION: u64 = 1;
pub const STEP: &str = "chromium";
pub const LOCAL_STATE_LIMIT: u64 = 16 * 1024 * 1024;
pub const SPACE_MARGIN: u64 = 256 * 1024 * 1024;
pub const CHROMIUM_KEY_BYTES: usize = 32;
const PROGRESS_LIMIT: u64 = 4 * 1024 * 1024;
const REPORT_LIMIT: u64 = 1024 * 1024;
const DEPTH_LIMIT: usize = 48;
const COPY_WORKERS: usize = 4;
const COPY_BUFFER: usize = 1024 * 1024;
const DPAPI_PREFIX: &[u8] = b"DPAPI";
const ATTEMPT_CAP: u64 = 1_000_000;
const MEBIBYTE: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromiumStage {
    Layout,
    Lock,
    InUse,
    LocalState,
    Scan,
    Space,
    Staging,
    Backup,
    Swap,
    Progress,
    Report,
    Marker,
}

const STAGES: [ChromiumStage; 12] = [
    ChromiumStage::Layout,
    ChromiumStage::Lock,
    ChromiumStage::InUse,
    ChromiumStage::LocalState,
    ChromiumStage::Scan,
    ChromiumStage::Space,
    ChromiumStage::Staging,
    ChromiumStage::Backup,
    ChromiumStage::Swap,
    ChromiumStage::Progress,
    ChromiumStage::Report,
    ChromiumStage::Marker,
];

impl ChromiumStage {
    pub fn as_str(self) -> &'static str {
        match self {
            ChromiumStage::Layout => "layout",
            ChromiumStage::Lock => "lock",
            ChromiumStage::InUse => "in_use",
            ChromiumStage::LocalState => "local_state",
            ChromiumStage::Scan => "scan",
            ChromiumStage::Space => "space",
            ChromiumStage::Staging => "staging",
            ChromiumStage::Backup => "backup",
            ChromiumStage::Swap => "swap",
            ChromiumStage::Progress => "progress",
            ChromiumStage::Report => "report",
            ChromiumStage::Marker => "marker",
        }
    }

    pub fn parse(text: &str) -> Option<ChromiumStage> {
        STAGES.into_iter().find(|stage| stage.as_str() == text)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChromiumCounts {
    pub profiles: u64,
    pub profiles_replaced: u64,
    pub webui_profiles_backed_up: u64,
    pub webui_profiles_left: u64,
    pub files: u64,
    pub megabytes: u64,
    pub skipped_links: u64,
    pub skipped_invalid: u64,
    pub skipped_clash: u64,
    pub key_carried: u64,
    pub key_shared: u64,
    pub key_missing: u64,
    pub key_unreadable: u64,
    pub local_state_kept: u64,
    pub local_state_malformed: u64,
    pub staging_cleared: u64,
    pub swap_rolled_back: u64,
    pub partials_swept: u64,
}

impl ChromiumCounts {
    pub fn skipped(&self) -> u64 {
        self.skipped_links + self.skipped_invalid + self.skipped_clash + self.key_unreadable
    }

    pub fn fields(&self) -> [(&'static str, u64); 18] {
        [
            ("profiles", self.profiles),
            ("profiles_replaced", self.profiles_replaced),
            ("webui_profiles_backed_up", self.webui_profiles_backed_up),
            ("webui_profiles_left", self.webui_profiles_left),
            ("files", self.files),
            ("megabytes", self.megabytes),
            ("skipped_links", self.skipped_links),
            ("skipped_invalid", self.skipped_invalid),
            ("skipped_clash", self.skipped_clash),
            ("key_carried", self.key_carried),
            ("key_shared", self.key_shared),
            ("key_missing", self.key_missing),
            ("key_unreadable", self.key_unreadable),
            ("local_state_kept", self.local_state_kept),
            ("local_state_malformed", self.local_state_malformed),
            ("staging_cleared", self.staging_cleared),
            ("swap_rolled_back", self.swap_rolled_back),
            ("partials_swept", self.partials_swept),
        ]
    }
}

#[derive(Clone, Debug)]
pub struct ChromiumReport {
    pub outcome: Outcome,
    pub failed_stage: Option<ChromiumStage>,
    pub counts: ChromiumCounts,
    pub duration_ms: u64,
    pub attempt: u64,
    pub prior_failed_stage: Option<ChromiumStage>,
    pub run: String,
}

impl ChromiumReport {
    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert("version".into(), json!(REPORT_VERSION));
        object.insert("step".into(), json!(STEP));
        object.insert("run".into(), json!(self.run));
        object.insert("outcome".into(), json!(self.outcome.as_str()));
        if let Some(stage) = self.failed_stage {
            object.insert("failed_stage".into(), json!(stage.as_str()));
        }
        object.insert("attempt".into(), json!(self.attempt));
        if let Some(stage) = self.prior_failed_stage {
            object.insert("prior_failed_stage".into(), json!(stage.as_str()));
        }
        object.insert("duration_ms".into(), json!(self.duration_ms));
        let counts: Map<String, Value> = self
            .counts
            .fields()
            .into_iter()
            .map(|(name, value)| (name.to_string(), json!(value)))
            .collect();
        object.insert("counts".into(), Value::Object(counts));
        Value::Object(object)
    }

    pub fn exit_code(&self) -> u8 {
        self.outcome.exit_code()
    }
}

fn of_step(report: &Value) -> bool {
    report.get("version").and_then(Value::as_u64) == Some(REPORT_VERSION)
        && report.get("step").and_then(Value::as_str) == Some(STEP)
        && valid_run(report)
        && report.get("attempt").is_some_and(Value::is_u64)
}

pub fn valid_chromium_marker(marker: &Value) -> bool {
    let finished = ["migrated", "migrated_with_skips", "nothing_to_migrate"];
    let counts_ok = marker
        .get("counts")
        .and_then(Value::as_object)
        .is_some_and(|counts| {
            ChromiumCounts::default()
                .fields()
                .iter()
                .all(|(name, _)| counts.get(*name).is_some_and(Value::is_u64))
        });
    of_step(marker)
        && marker
            .get("outcome")
            .and_then(Value::as_str)
            .is_some_and(|outcome| finished.contains(&outcome))
        && counts_ok
        && marker.get("failed_stage").is_none()
        && marker.get("duration_ms").is_some_and(Value::is_u64)
}

pub fn valid_chromium_attempt(report: &Value) -> bool {
    let written = [
        "failed",
        "busy",
        "migrated",
        "migrated_with_skips",
        "nothing_to_migrate",
    ];
    of_step(report)
        && report
            .get("outcome")
            .and_then(Value::as_str)
            .is_some_and(|outcome| written.contains(&outcome))
}

fn prior_failed_stage(previous: &Value) -> Option<ChromiumStage> {
    let stage_of = |field: &str| {
        previous
            .get(field)
            .and_then(Value::as_str)
            .and_then(ChromiumStage::parse)
    };
    let failed = matches!(
        previous.get("outcome").and_then(Value::as_str),
        Some("failed" | "busy")
    );
    failed
        .then(|| stage_of("failed_stage"))
        .flatten()
        .or_else(|| stage_of("prior_failed_stage"))
}

pub fn read_chromium_marker(webui_data: &std::path::Path) -> Option<Value> {
    read_report(&Root::new(webui_data).ok()?, names::CHROMIUM_MARKER_NAME)
        .filter(valid_chromium_marker)
}

pub fn read_chromium_attempt(webui_data: &std::path::Path) -> Option<Value> {
    read_report(&Root::new(webui_data).ok()?, names::CHROMIUM_ATTEMPT_NAME)
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let value = |byte: u8| -> Option<u32> {
        Some(match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let body = text.trim_end_matches('=');
    if !text.len().is_multiple_of(4) || text.len() - body.len() > 2 || body.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(body.len() * 3 / 4);
    for chunk in body.as_bytes().chunks(4) {
        let mut word = 0u32;
        for (index, byte) in chunk.iter().enumerate() {
            word |= value(*byte)? << (18 - 6 * index);
        }
        let bytes = word.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len()]);
    }
    Some(out)
}

pub fn chromium_key_opens(sealer: &dyn Sealer, encrypted_key: &str) -> bool {
    base64_decode(encrypted_key)
        .and_then(|bytes| bytes.strip_prefix(DPAPI_PREFIX).map(<[u8]>::to_vec))
        .and_then(|sealed| sealer.open_unbound(&sealed))
        .is_some_and(|plain| plain.len() == CHROMIUM_KEY_BYTES)
}

fn encrypted_key(local_state: &Map<String, Value>) -> Option<&str> {
    local_state.get("os_crypt")?.get("encrypted_key")?.as_str()
}

enum RnwKey {
    Missing,
    Unreadable,
    Ready(String),
}

impl RnwKey {
    fn encrypted_key(&self) -> Option<&str> {
        match self {
            RnwKey::Ready(encrypted_key) => Some(encrypted_key),
            _ => None,
        }
    }
}

fn rnw_key(source: &Dir, sealer: &dyn Sealer) -> io::Result<RnwKey> {
    let bytes = match source.read(names::LOCAL_STATE, LOCAL_STATE_LIMIT)? {
        Fetched::Missing => return Ok(RnwKey::Missing),
        Fetched::Data(bytes) => bytes,
        _ => return Ok(RnwKey::Unreadable),
    };
    let Ok(Value::Object(state)) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(RnwKey::Unreadable);
    };
    match encrypted_key(&state) {
        Some(key) if chromium_key_opens(sealer, key) => Ok(RnwKey::Ready(key.to_string())),
        _ => Ok(RnwKey::Unreadable),
    }
}

enum WebUIState {
    Missing,
    Oversized,
    Malformed,
    Parsed(Map<String, Value>),
}

impl WebUIState {
    fn encrypted_key(&self) -> Option<&str> {
        match self {
            WebUIState::Parsed(state) => encrypted_key(state),
            _ => None,
        }
    }

    fn exists(&self) -> bool {
        !matches!(self, WebUIState::Missing)
    }
}

fn webui_state(chromium: Option<&Dir>) -> io::Result<WebUIState> {
    let Some(chromium) = chromium else {
        return Ok(WebUIState::Missing);
    };
    match chromium.read(names::LOCAL_STATE, LOCAL_STATE_LIMIT)? {
        Fetched::Missing => Ok(WebUIState::Missing),
        Fetched::Data(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(state)) => Ok(WebUIState::Parsed(state)),
            _ => Ok(WebUIState::Malformed),
        },
        Fetched::TooLarge => Ok(WebUIState::Oversized),
        _ => Err(fsafe::unsafe_path(names::LOCAL_STATE.into())),
    }
}

pub fn merged_local_state(existing: Option<&Map<String, Value>>, encrypted_key: &str) -> Vec<u8> {
    let mut state = existing.cloned().unwrap_or_default();
    let mut os_crypt = match state.remove("os_crypt") {
        Some(Value::Object(os_crypt)) => os_crypt,
        _ => Map::new(),
    };
    os_crypt.insert("encrypted_key".into(), json!(encrypted_key));
    state.insert("os_crypt".into(), Value::Object(os_crypt));
    serde_json::to_vec(&Value::Object(state)).unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Replace,
    Restored,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Mode::Replace => "replace",
            Mode::Restored => "restored",
        }
    }
}

#[derive(Clone, Debug)]
struct Progress {
    mode: Mode,
    key: Option<String>,
    skipped: [u64; 3],
    profiles: Vec<(String, String)>,
    staged: bool,
    local_state: bool,
    installed: BTreeSet<String>,
    kept: Vec<String>,
    key_lost: [u64; 2],
}

impl Progress {
    fn to_json(&self) -> Value {
        json!({
            "version": REPORT_VERSION,
            "mode": self.mode.as_str(),
            "key": self.key,
            "skipped": self.skipped,
            "profiles": self.profiles.iter().map(|(from, to)| json!([from, to])).collect::<Vec<_>>(),
            "staged": self.staged,
            "local_state": self.local_state,
            "installed": self.installed.iter().collect::<Vec<_>>(),
            "kept": self.kept,
            "key_lost": self.key_lost,
        })
    }

    fn parse(value: &Value, direction: Direction) -> Option<Progress> {
        if value.get("version")?.as_u64()? != REPORT_VERSION {
            return None;
        }
        let mode = match value.get("mode")?.as_str()? {
            "replace" => Mode::Replace,
            "restored" => Mode::Restored,
            _ => return None,
        };
        let key = match value.get("key")? {
            Value::Null => None,
            Value::String(key) => Some(key.clone()),
            _ => return None,
        };
        let skipped = value.get("skipped")?.as_array()?;
        let skipped: [u64; 3] = [
            skipped.first()?.as_u64()?,
            skipped.get(1)?.as_u64()?,
            skipped.get(2)?.as_u64()?,
        ];
        let mut profiles = Vec::new();
        for pair in value.get("profiles")?.as_array()? {
            let pair = pair.as_array()?;
            let (from, to) = (pair.first()?.as_str()?, pair.get(1)?.as_str()?);
            if pair.len() != 2 || direction.profile_folder(from).as_deref() != Some(to) {
                return None;
            }
            profiles.push((from.to_string(), to.to_string()));
        }
        let targets: BTreeSet<&str> = profiles.iter().map(|(_, to)| to.as_str()).collect();
        if targets.len() != profiles.len() {
            return None;
        }
        let mut installed = BTreeSet::new();
        for name in value.get("installed")?.as_array()? {
            let name = name.as_str()?;
            if !targets.contains(name) {
                return None;
            }
            installed.insert(name.to_string());
        }
        let local_state = value.get("local_state")?.as_bool()?;
        if !local_state && !installed.is_empty() {
            return None;
        }
        let mut kept = Vec::new();
        for name in value
            .get("kept")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            kept.push(name.as_str()?.to_string());
        }
        Some(Progress {
            mode,
            key,
            skipped,
            profiles,
            staged: value.get("staged")?.as_bool()?,
            local_state,
            installed,
            kept,
            key_lost: [0, 1].map(|at| value["key_lost"][at].as_u64().unwrap_or_default()),
        })
    }
}

enum Step {
    Nothing,
    Busy,
    Done,
}

type StepResult<T> = Result<T, (ChromiumStage, io::Error)>;

#[derive(Debug)]
struct Crash;

impl std::fmt::Display for Crash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stopped as if the process had been killed")
    }
}

impl std::error::Error for Crash {}

fn crashed(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<Crash>())
}

struct Job {
    from: Arc<Dir>,
    to: Arc<Dir>,
    name: String,
    len: u64,
}

fn modified(meta: &std::fs::Metadata) -> Option<SystemTime> {
    meta.modified().ok()
}

const READ_TRIES: u32 = 5;

fn opened_source(dir: &Dir, name: &str) -> io::Result<Opened> {
    let mut tries = 1;
    loop {
        match dir.open_source(name) {
            Err(error) if tries < READ_TRIES && !fsafe::is_unsafe(&error) => {
                std::thread::sleep(std::time::Duration::from_millis(100 * u64::from(tries)));
                tries += 1;
            }
            other => return other,
        }
    }
}

enum Copied {
    Bytes(u64),
    Vanished,
    Link,
    Invalid,
}

fn copy_one(job: &Job, buffer: &mut [u8]) -> io::Result<Copied> {
    let (mut source, meta) = match opened_source(&job.from, &job.name)? {
        Opened::File(file, meta) => (file, meta),
        Opened::Missing => return Ok(Copied::Vanished),
        Opened::Link => return Ok(Copied::Link),
        Opened::NotRegular | Opened::HardLinked => return Ok(Copied::Invalid),
    };
    let (staged, copied) = job.to.stage_copy(&mut source, buffer, modified(&meta))?;
    job.to.commit(staged, &job.name)?;
    Ok(Copied::Bytes(copied))
}

const MOVE_TRIES: u32 = 20;

fn held_by_another_process(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

fn moved(mut attempt: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut tries = 1;
    loop {
        match attempt() {
            Err(error) if tries < MOVE_TRIES && held_by_another_process(&error) => {
                std::thread::sleep(std::time::Duration::from_millis(50 * u64::from(tries)));
                tries += 1;
            }
            other => return other,
        }
    }
}

fn out_of_space(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::StorageFull
        || matches!(error.raw_os_error(), Some(code) if cfg!(windows) && (code == 39 || code == 112))
}

fn has_preferences(dir: &Dir, name: &str) -> io::Result<bool> {
    let Some(profile) = dir.child(name, false)? else {
        return Ok(false);
    };
    Ok(profile.entry("Preferences")? == Entry::File)
}

enum Undo {
    MovedAside(String),
    LocalState { previous: bool },
    Installed(String),
}

struct Run<'a> {
    direction: Direction,
    webui: &'a Root,
    sealer: &'a dyn Sealer,
    faults: &'a Faults,
    run: String,
    counts: ChromiumCounts,
    commits: usize,
    kept: Option<Dir>,
    journal: Vec<Undo>,
    rollback_steps: usize,
}

mod migration;
mod recovery;
mod staging;
mod swap;

pub use migration::{migrate_chromium, return_chromium, return_chromium_again};
