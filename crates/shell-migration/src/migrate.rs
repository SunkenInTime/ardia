use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

use serde_json::{json, Map, Value};
use zeroize::Zeroizing;

use crate::credentials::{self, Assembled, StoredCredential};
use crate::fsafe::{self, Dir, Entry, Fetched, Root};
use crate::names;

pub const MARKER_VERSION: u64 = 1;
pub const DOCUMENT_LIMIT: u64 = 64 * 1024 * 1024;
pub const CONFIG_LIMIT: u64 = 4 * 1024 * 1024;
pub const SYNC_KEY_LIMIT: u64 = 64 * 1024;
pub const SECRET_FILE_LIMIT: u64 = 1024 * 1024;
pub const SYNC_KEY_BYTES: usize = 32;
const ATTEMPT_CAP: u64 = 1_000_000;

pub trait Sealer {
    fn seal(&self, plain: &[u8], purpose: &str) -> io::Result<Vec<u8>>;
    fn open(&self, sealed: &[u8], purpose: &str) -> Option<Zeroizing<Vec<u8>>>;
    fn open_unbound(&self, sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        self.open(sealed, "")
    }
}

pub trait Vault {
    fn list(&self, prefix: &str) -> io::Result<Vec<StoredCredential>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub rnw_data: PathBuf,
    pub rnw_config: PathBuf,
    pub rnw_chromium: PathBuf,
    pub webui_data: PathBuf,
    pub credential_prefix: String,
    pub test_instance: bool,
}

pub const WEBUI_FOLDER: &str = "Ardia WebUI";
pub const RNW_FOLDER: &str = "Ardia";

impl Layout {
    pub fn standard(local_app_data: &Path, roaming_app_data: &Path, test_instance: bool) -> Layout {
        Layout {
            rnw_data: local_app_data.join(RNW_FOLDER),
            rnw_config: roaming_app_data.join(RNW_FOLDER),
            rnw_chromium: local_app_data
                .join(RNW_FOLDER)
                .join(names::CHROMIUM_USER_DATA),
            webui_data: local_app_data.join(WEBUI_FOLDER),
            credential_prefix: names::credential_prefix(None),
            test_instance,
        }
    }

    pub fn back_to_app(local_app_data: &Path, test_instance: bool) -> Layout {
        let source = local_app_data.join(WEBUI_FOLDER);
        Layout {
            rnw_config: source.clone(),
            rnw_chromium: source.join(names::CHROMIUM_FOLDER),
            rnw_data: source,
            webui_data: local_app_data.join(RNW_FOLDER),
            credential_prefix: names::credential_prefix(None),
            test_instance,
        }
    }

    pub fn custom(rnw_data: &str, webui_data: &Path, test_instance: bool) -> Layout {
        let rnw = PathBuf::from(rnw_data);
        Layout {
            rnw_config: rnw.join(names::CONFIG_FOLDER),
            rnw_chromium: rnw.join(names::CHROMIUM_FOLDER),
            rnw_data: rnw,
            webui_data: webui_data.to_path_buf(),
            credential_prefix: names::credential_prefix(Some(rnw_data)),
            test_instance,
        }
    }
}

#[derive(Default)]
pub struct Faults {
    pub fail_at_commit: Option<usize>,
    pub fail_at_file: Option<usize>,
    pub free_space: Option<u64>,
    pub crash_at_commit: Option<usize>,
    pub crash_in_rollback_at: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Migrated,
    MigratedWithSkips,
    AlreadyMigrated,
    NothingToMigrate,
    Busy,
    Refused,
    Failed,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Migrated => "migrated",
            Outcome::MigratedWithSkips => "migrated_with_skips",
            Outcome::AlreadyMigrated => "already_migrated",
            Outcome::NothingToMigrate => "nothing_to_migrate",
            Outcome::Busy => "busy",
            Outcome::Refused => "refused",
            Outcome::Failed => "failed",
        }
    }

    pub(crate) fn exit_code(self) -> u8 {
        match self {
            Outcome::Migrated
            | Outcome::MigratedWithSkips
            | Outcome::AlreadyMigrated
            | Outcome::NothingToMigrate => 0,
            Outcome::Failed => 1,
            Outcome::Refused => 2,
            Outcome::Busy => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Layout,
    Lock,
    Documents,
    Config,
    SyncKeys,
    Credentials,
    Report,
    Marker,
}

impl Stage {
    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Layout => "layout",
            Stage::Lock => "lock",
            Stage::Documents => "documents",
            Stage::Config => "config",
            Stage::SyncKeys => "sync_keys",
            Stage::Credentials => "credentials",
            Stage::Report => "report",
            Stage::Marker => "marker",
        }
    }

    pub fn parse(text: &str) -> Option<Stage> {
        [
            Stage::Layout,
            Stage::Lock,
            Stage::Documents,
            Stage::Config,
            Stage::SyncKeys,
            Stage::Credentials,
            Stage::Report,
            Stage::Marker,
        ]
        .into_iter()
        .find(|stage| stage.as_str() == text)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub documents: u64,
    pub placement: u64,
    pub config_files: u64,
    pub sync_keys: u64,
    pub credentials: u64,
    pub unchanged: u64,
    pub kept_aside: u64,
    pub skipped_links: u64,
    pub skipped_invalid: u64,
    pub skipped_too_large: u64,
    pub skipped_case_clash: u64,
    pub sync_keys_unreadable: u64,
    pub credentials_incomplete: u64,
    pub credential_chunks_orphaned: u64,
    pub partials_swept: u64,
}

impl Counts {
    fn skipped(&self) -> u64 {
        self.skipped_links
            + self.skipped_invalid
            + self.skipped_too_large
            + self.skipped_case_clash
            + self.sync_keys_unreadable
            + self.credentials_incomplete
            + self.credential_chunks_orphaned
    }

    fn fields(&self) -> [(&'static str, u64); 15] {
        [
            ("documents", self.documents),
            ("placement", self.placement),
            ("config_files", self.config_files),
            ("sync_keys", self.sync_keys),
            ("credentials", self.credentials),
            ("unchanged", self.unchanged),
            ("kept_aside", self.kept_aside),
            ("skipped_links", self.skipped_links),
            ("skipped_invalid", self.skipped_invalid),
            ("skipped_too_large", self.skipped_too_large),
            ("skipped_case_clash", self.skipped_case_clash),
            ("sync_keys_unreadable", self.sync_keys_unreadable),
            ("credentials_incomplete", self.credentials_incomplete),
            (
                "credential_chunks_orphaned",
                self.credential_chunks_orphaned,
            ),
            ("partials_swept", self.partials_swept),
        ]
    }
}

#[derive(Clone, Debug)]
pub struct Report {
    pub outcome: Outcome,
    pub failed_stage: Option<Stage>,
    pub counts: Counts,
    pub duration_ms: u64,
    pub attempt: u64,
    pub prior_failed_stage: Option<Stage>,
    pub run: String,
}

impl Report {
    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert("version".into(), json!(MARKER_VERSION));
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
        let mut counts = Map::new();
        for (name, value) in self.counts.fields() {
            counts.insert(name.into(), json!(value));
        }
        object.insert("counts".into(), Value::Object(counts));
        Value::Object(object)
    }

    pub fn exit_code(&self) -> u8 {
        self.outcome.exit_code()
    }
}

enum Placed {
    Written,
    Unchanged,
    Skipped,
}

type StepResult = Result<(), (Stage, io::Error)>;

struct Migration<'a> {
    layout: &'a Layout,
    webui: &'a Root,
    rnw_data: Option<&'a Root>,
    rnw_config: Option<&'a Root>,
    sealer: &'a dyn Sealer,
    faults: &'a Faults,
    counts: Counts,
    commits: usize,
}

fn absolute(path: &Path) -> bool {
    path.is_absolute()
        && !path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
}

fn resolved(path: &Path) -> io::Result<PathBuf> {
    let mut existing = path.to_path_buf();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    loop {
        match fs::canonicalize(&existing) {
            Ok(canonical) => {
                let mut full = fsafe::plain(canonical);
                for part in rest.iter().rev() {
                    full.push(part);
                }
                return Ok(full);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let Some(name) = existing.file_name().map(|n| n.to_os_string()) else {
                    return Err(error);
                };
                rest.push(name);
                if !existing.pop() {
                    return Err(error);
                }
            }
            Err(error) => return Err(error),
        }
    }
}

pub fn overlapping(a: &Path, b: &Path) -> bool {
    fsafe::within(a, b) || fsafe::within(b, a)
}

pub(crate) fn source_root(path: &Path) -> Result<Option<Root>, ()> {
    match fsafe::entry(path) {
        Ok(Entry::Missing) => Ok(None),
        Ok(Entry::Directory) => Root::new(path).map(Some).map_err(|_| ()),
        _ => Err(()),
    }
}

pub fn check_layout(layout: &Layout) -> io::Result<()> {
    for path in [
        &layout.rnw_data,
        &layout.rnw_config,
        &layout.rnw_chromium,
        &layout.webui_data,
    ] {
        if !absolute(path) {
            return Err(fsafe::unsafe_path(path.clone()));
        }
    }
    for path in [&layout.rnw_data, &layout.rnw_config, &layout.webui_data] {
        fsafe::check_ancestors(path)?;
    }
    let webui = resolved(&layout.webui_data)?;
    fsafe::check_ancestors(&layout.rnw_chromium)?;
    for theirs in [&layout.rnw_data, &layout.rnw_config, &layout.rnw_chromium] {
        if overlapping(&webui, &resolved(theirs)?) || overlapping(&layout.webui_data, theirs) {
            return Err(fsafe::unsafe_path(theirs.clone()));
        }
    }
    for root in [&layout.rnw_data, &layout.rnw_config, &layout.webui_data] {
        if matches!(
            fsafe::entry(root)?,
            Entry::Link | Entry::File | Entry::Other
        ) {
            return Err(fsafe::unsafe_path(root.clone()));
        }
    }
    Ok(())
}

pub(crate) struct MigrationLock {
    file: fs::File,
}

pub(crate) enum Locking {
    Held(MigrationLock),
    Busy,
    Unsafe,
    Failed,
}

impl MigrationLock {
    pub(crate) fn take(webui: &Root) -> Locking {
        let file = match webui.dir().open_lock(names::LOCK_NAME) {
            Ok(file) => file,
            Err(error) if fsafe::is_unsafe(&error) => return Locking::Unsafe,
            Err(_) => return Locking::Failed,
        };
        match file.try_lock() {
            Ok(()) => Locking::Held(MigrationLock { file }),
            Err(fs::TryLockError::WouldBlock) => Locking::Busy,
            Err(fs::TryLockError::Error(_)) => Locking::Failed,
        }
    }
}

impl Drop for MigrationLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

pub(crate) fn read_report(root: &Root, name: &str) -> Option<Value> {
    match root.dir().read(name, SECRET_FILE_LIMIT).ok()? {
        Fetched::Data(bytes) => serde_json::from_slice::<Value>(&bytes)
            .ok()
            .filter(Value::is_object),
        _ => None,
    }
}

pub(crate) fn valid_run(report: &Value) -> bool {
    report
        .get("run")
        .and_then(Value::as_str)
        .is_some_and(|run| {
            run.len() == 32
                && run
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

pub fn valid_attempt_report(report: &Value) -> bool {
    let written = [
        Outcome::Failed,
        Outcome::Migrated,
        Outcome::MigratedWithSkips,
        Outcome::NothingToMigrate,
    ];
    report.get("version").and_then(Value::as_u64) == Some(MARKER_VERSION)
        && valid_run(report)
        && report
            .get("outcome")
            .and_then(Value::as_str)
            .is_some_and(|outcome| written.iter().any(|known| known.as_str() == outcome))
        && report.get("attempt").is_some_and(Value::is_u64)
}

fn prior_failed_stage(previous: &Value) -> Option<Stage> {
    let stage_of = |field: &str| {
        previous
            .get(field)
            .and_then(Value::as_str)
            .and_then(Stage::parse)
    };
    let failed = previous.get("outcome").and_then(Value::as_str) == Some("failed");
    failed
        .then(|| stage_of("failed_stage"))
        .flatten()
        .or_else(|| stage_of("prior_failed_stage"))
}

pub fn valid_marker(marker: &Value) -> bool {
    let finished = ["migrated", "migrated_with_skips", "nothing_to_migrate"];
    let run_ok = valid_run(marker);
    let outcome_ok = marker
        .get("outcome")
        .and_then(Value::as_str)
        .is_some_and(|outcome| finished.contains(&outcome));
    let counts_ok = marker
        .get("counts")
        .and_then(Value::as_object)
        .is_some_and(|counts| {
            Counts::default()
                .fields()
                .iter()
                .all(|(name, _)| counts.get(*name).is_some_and(Value::is_u64))
        });
    marker.get("version").and_then(Value::as_u64) == Some(MARKER_VERSION)
        && run_ok
        && outcome_ok
        && counts_ok
        && marker.get("failed_stage").is_none()
        && marker.get("attempt").is_some_and(Value::is_u64)
        && marker.get("duration_ms").is_some_and(Value::is_u64)
}

fn marker_in(root: &Root) -> Option<Value> {
    read_report(root, names::MARKER_NAME).filter(valid_marker)
}

pub fn read_marker(webui_data: &Path) -> Option<Value> {
    marker_in(&Root::new(webui_data).ok()?)
}

pub fn read_attempt(webui_data: &Path) -> Option<Value> {
    read_report(&Root::new(webui_data).ok()?, names::ATTEMPT_NAME)
}

fn report_bytes(report: &Report) -> io::Result<Vec<u8>> {
    serde_json::to_vec_pretty(&report.to_json()).map_err(io::Error::other)
}

fn write_report(root: &Root, name: &str, report: &Report) -> io::Result<()> {
    root.dir().write(name, &report_bytes(report)?)
}

mod filenames;
pub use filenames::{content_tag, kept_name};

mod transfer;

pub fn migrate(layout: &Layout, sealer: &dyn Sealer, vault: &dyn Vault, faults: &Faults) -> Report {
    let started = Instant::now();
    let mut report = Report {
        outcome: Outcome::Failed,
        failed_stage: None,
        counts: Counts::default(),
        duration_ms: 0,
        attempt: 1,
        prior_failed_stage: None,
        run: fsafe::run_id(),
    };
    let finish = |mut report: Report| {
        report.duration_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        report
    };
    let refuse = |mut report: Report, stage: Stage| {
        report.outcome = Outcome::Refused;
        report.failed_stage = Some(stage);
        finish(report)
    };

    if check_layout(layout).is_err() {
        return refuse(report, Stage::Layout);
    }
    let webui = match Root::open_or_create(&layout.webui_data) {
        Ok(webui) => webui,
        Err(error) if fsafe::is_unsafe(&error) => return refuse(report, Stage::Layout),
        Err(_) => {
            report.failed_stage = Some(Stage::Layout);
            return finish(report);
        }
    };
    let (Ok(rnw_data), Ok(rnw_config)) = (
        source_root(&layout.rnw_data),
        source_root(&layout.rnw_config),
    ) else {
        return refuse(report, Stage::Layout);
    };
    let overlaps = [rnw_data.as_ref(), rnw_config.as_ref()]
        .into_iter()
        .flatten()
        .any(|root| overlapping(&root.resolved, &webui.resolved));
    if overlaps {
        return refuse(report, Stage::Layout);
    }

    let lock = match MigrationLock::take(&webui) {
        Locking::Held(lock) => lock,
        Locking::Unsafe => return refuse(report, Stage::Lock),
        Locking::Busy => {
            report.outcome = Outcome::Busy;
            report.failed_stage = Some(Stage::Lock);
            return finish(report);
        }
        Locking::Failed => {
            report.failed_stage = Some(Stage::Lock);
            return finish(report);
        }
    };

    if !matches!(
        webui.dir().entry(names::MARKER_NAME),
        Ok(Entry::Missing | Entry::File)
    ) {
        return refuse(report, Stage::Marker);
    }
    if marker_in(&webui).is_some() {
        report.outcome = Outcome::AlreadyMigrated;
        return finish(report);
    }
    let previous = read_report(&webui, names::ATTEMPT_NAME).filter(valid_attempt_report);
    report.attempt = previous
        .as_ref()
        .and_then(|previous| previous.get("attempt").and_then(Value::as_u64))
        .map_or(1, |previous| previous.saturating_add(1).min(ATTEMPT_CAP));
    report.prior_failed_stage = previous.as_ref().and_then(prior_failed_stage);
    let failed = |mut report: Report, stage: Stage| {
        report.outcome = Outcome::Failed;
        report.failed_stage = Some(stage);
        let mut report = finish(report);
        if write_report(&webui, names::ATTEMPT_NAME, &report).is_err() {
            report.failed_stage = Some(Stage::Report);
        }
        report
    };

    let stored = match vault.list(&layout.credential_prefix) {
        Ok(stored) => stored,
        Err(_) => return failed(report, Stage::Credentials),
    };
    let nothing = rnw_data.is_none() && rnw_config.is_none() && stored.is_empty();

    let mut migration = Migration {
        layout,
        webui: &webui,
        rnw_data: rnw_data.as_ref(),
        rnw_config: rnw_config.as_ref(),
        sealer,
        faults,
        counts: Counts::default(),
        commits: 0,
    };
    let stepped = if nothing {
        migration.sweep().map_err(|e| (Stage::Lock, e))
    } else {
        migration.steps(stored)
    };
    report.counts = migration.counts.clone();
    if let Err((stage, _error)) = stepped {
        return failed(report, stage);
    }
    report.outcome = if nothing {
        Outcome::NothingToMigrate
    } else if report.counts.skipped() > 0 {
        Outcome::MigratedWithSkips
    } else {
        Outcome::Migrated
    };
    let report = finish(report);
    let root = webui.dir();
    let attempt = report_bytes(&report)
        .and_then(|bytes| root.stage(&bytes))
        .and_then(|staged| migration.commit(root, staged, names::ATTEMPT_NAME));
    if attempt.is_err() {
        return failed(report, Stage::Report);
    }
    let marker = report_bytes(&report)
        .and_then(|bytes| root.stage(&bytes))
        .and_then(|staged| migration.commit(root, staged, names::MARKER_NAME));
    if marker.is_err() {
        return failed(report, Stage::Marker);
    }
    drop(lock);
    report
}
