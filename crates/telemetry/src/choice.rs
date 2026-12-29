use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::ids::{now_ms, uuidv4};
use crate::store;

pub const STATE_DOC: &str = "telemetry.json";
pub const STATE_VERSION: u64 = 2;
pub(crate) const CRASH_CURSOR: &str = "crashCursor";
pub(crate) const CRASHES_SINCE: &str = "crashesSince";

pub const WATCH_FIELDS: [&str; 6] = [
    "watchReport",
    "watchStartedAt",
    "watchUntil",
    "sharingUntil",
    "watchCountedMs",
    "watchCheckedAt",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchEnd {
    Expired,
    Clock,
    Stopped,
}

impl WatchEnd {
    pub fn as_str(self) -> &'static str {
        match self {
            WatchEnd::Expired => "expired",
            WatchEnd::Clock => "clock",
            WatchEnd::Stopped => "stopped",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchCheck {
    Idle,
    Running { counted_ms: i64, left_ms: i64 },
    Ended(WatchEnd),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    doc: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub sharing: bool,
    pub epoch: Option<String>,
    pub decided: bool,
    pub ask_done: bool,
    pub install_id: Option<String>,
    pub watch_report: Option<String>,
    pub watch_until: Option<i64>,
    pub sharing_until: Option<i64>,
}

fn number(value: Option<&Value>) -> Option<i64> {
    let number = value?.as_f64()?;
    number.is_finite().then_some(number as i64)
}

fn text(value: Option<&Value>) -> Option<String> {
    value?.as_str().map(str::to_owned)
}

impl Saved {
    pub fn read(dir: &Path) -> Saved {
        let doc = store::read_json(&dir.join(STATE_DOC))
            .and_then(|value| match value {
                Value::Object(doc) => Some(doc),
                _ => None,
            })
            .unwrap_or_default();
        Saved::from_doc(doc)
    }

    pub fn from_doc(mut doc: Map<String, Value>) -> Saved {
        doc.shift_remove("version");
        let install_id = text(doc.get("installId")).filter(|id| !id.is_empty());
        let sharing =
            doc.get("sharing").and_then(Value::as_bool) == Some(true) && install_id.is_some();
        doc.insert("sharing".into(), json!(sharing));
        doc.insert(
            "installId".into(),
            install_id.clone().map_or(Value::Null, Value::String),
        );
        let watch_valid = {
            let report = text(doc.get("watchReport")).filter(|r| !r.is_empty());
            let started = number(doc.get("watchStartedAt"));
            let until = number(doc.get("watchUntil"));
            matches!((report, started, until), (Some(_), Some(s), Some(u)) if u > s)
        };
        if !watch_valid {
            for field in WATCH_FIELDS {
                doc.insert(
                    field.into(),
                    if field == "watchCountedMs" {
                        json!(0)
                    } else {
                        Value::Null
                    },
                );
            }
        }
        if text(doc.get("epoch")).filter(|e| !e.is_empty()).is_none() {
            let legacy = sharing.then(|| {
                format!(
                    "legacy:{}:{}",
                    install_id.clone().unwrap_or_default(),
                    number(doc.get("decidedAt")).unwrap_or(0)
                )
            });
            doc.insert("epoch".into(), legacy.map_or(Value::Null, Value::String));
        }
        Saved { doc }
    }

    pub fn doc(&self) -> &Map<String, Value> {
        &self.doc
    }

    pub fn sharing(&self) -> bool {
        self.doc.get("sharing").and_then(Value::as_bool) == Some(true)
    }

    pub fn install_id(&self) -> Option<String> {
        text(self.doc.get("installId")).filter(|id| !id.is_empty())
    }

    pub fn epoch(&self) -> Option<String> {
        text(self.doc.get("epoch")).filter(|epoch| !epoch.is_empty())
    }

    pub fn number(&self, field: &str) -> Option<i64> {
        number(self.doc.get(field))
    }

    pub fn text(&self, field: &str) -> Option<String> {
        text(self.doc.get(field))
    }

    pub fn flag(&self, field: &str) -> bool {
        self.doc.get(field).and_then(Value::as_bool) == Some(true)
    }

    pub fn shown(&self) -> Shown {
        Shown {
            sharing: self.sharing(),
            epoch: self.sharing().then(|| self.epoch()).flatten(),
            decided: self.number("decidedAt").is_some(),
            ask_done: self.number("askDoneAt").is_some(),
            install_id: self.install_id(),
            watch_report: self.text("watchReport"),
            watch_until: self.number("watchUntil"),
            sharing_until: self.number("sharingUntil"),
        }
    }

    pub fn watch_report_now(&self, now: i64) -> Option<String> {
        let report = self.text("watchReport")?;
        let until = self.number("watchUntil")?;
        (now < until).then_some(report)
    }

    pub fn check_watch(&self, now: i64, steady_ms: Option<i64>) -> WatchCheck {
        let (Some(_), Some(started), Some(until)) = (
            self.text("watchReport"),
            self.number("watchStartedAt"),
            self.number("watchUntil"),
        ) else {
            return WatchCheck::Idle;
        };
        let span = until - started;
        let wall_delta = self.number("watchCheckedAt").map_or(0, |at| now - at);
        let same_session = steady_ms.is_some();
        if (wall_delta < 0 && !same_session) || now < started {
            return WatchCheck::Ended(WatchEnd::Clock);
        }
        let counted_ms = self.number("watchCountedMs").unwrap_or(0)
            + wall_delta.max(steady_ms.unwrap_or(0).max(0));
        if now >= until || counted_ms >= span {
            return WatchCheck::Ended(WatchEnd::Expired);
        }
        WatchCheck::Running {
            counted_ms,
            left_ms: (until - now).min(span - counted_ms),
        }
    }

    pub fn apply(&mut self, patch: Map<String, Value>) -> bool {
        self.apply_at(patch, now_ms())
    }

    pub(crate) fn apply_at(&mut self, patch: Map<String, Value>, now: i64) -> bool {
        let was_sharing = self.sharing();
        let was_id = self.install_id();
        let read_until = self.number(CRASH_CURSOR);
        let began = self.number(CRASHES_SINCE);
        for (key, value) in patch {
            self.doc.insert(key, value);
        }
        let replaced = was_id.is_some() && self.install_id() != was_id;
        let changed = self.sharing() != was_sharing || self.install_id() != was_id;
        if replaced || changed && self.sharing() {
            self.doc.extend(crashes_count_from(now));
        }
        self.keep_at_least(CRASHES_SINCE, began);
        self.keep_at_least(CRASH_CURSOR, read_until);
        let rotated = changed || self.epoch().is_none();
        if rotated {
            self.doc.insert("epoch".into(), Value::String(uuidv4()));
        }
        rotated
    }

    fn keep_at_least(&mut self, field: &str, before: Option<i64>) {
        if self.number(field) < before {
            self.doc.insert(field.into(), json!(before));
        }
    }

    pub fn to_json(&self) -> Vec<u8> {
        let mut doc = self.doc.clone();
        doc.insert("version".into(), json!(STATE_VERSION));
        serde_json::to_vec(&Value::Object(doc)).unwrap_or_default()
    }

    pub fn path(dir: &Path) -> PathBuf {
        dir.join(STATE_DOC)
    }
}

pub(crate) fn crashes_count_from(now: i64) -> Map<String, Value> {
    [CRASH_CURSOR, CRASHES_SINCE]
        .into_iter()
        .map(|field| (field.to_owned(), json!(now)))
        .collect()
}

pub fn new_identity(saved: &Saved, install_id: &str, session_id: &str) -> Map<String, Value> {
    let mut patch = no_watch(None);
    patch.shift_remove("watchEndedNotice");
    let keeps_sharing = saved.sharing() && saved.number("sharingUntil").is_none();
    patch.insert("sharing".into(), json!(keeps_sharing));
    patch.insert("installId".into(), json!(install_id));
    patch.insert(
        "sessionId".into(),
        json!(saved.text("sessionId").map(|_| session_id)),
    );
    patch.insert("context".into(), Value::Null);
    patch
}

pub fn opt_out(saved: &Saved, now: i64) -> Map<String, Value> {
    let mut patch = Map::new();
    patch.insert("decidedAt".into(), json!(now));
    patch.insert(
        "askDoneAt".into(),
        json!(saved.number("askDoneAt").unwrap_or(now)),
    );
    patch.insert("sharing".into(), json!(false));
    patch.insert("installId".into(), json!(saved.install_id()));
    patch.insert("context".into(), Value::Null);
    patch.extend(no_watch(saved.text("watchEndedNotice")));
    patch
}

pub fn no_watch(notice: Option<String>) -> Map<String, Value> {
    let mut patch = Map::new();
    for field in WATCH_FIELDS {
        patch.insert(
            field.into(),
            if field == "watchCountedMs" {
                json!(0)
            } else {
                Value::Null
            },
        );
    }
    patch.insert(
        "watchEndedNotice".into(),
        notice.map_or(Value::Null, Value::String),
    );
    patch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_needs_an_install_id_and_legacy_docs_get_an_epoch() {
        let saved = Saved::from_doc(
            json!({"sharing": true, "installId": ""})
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        assert!(!saved.sharing());
        assert_eq!(saved.epoch(), None);
        let legacy = Saved::from_doc(
            json!({"sharing": true, "installId": "abc", "decidedAt": 5, "version": 1})
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        assert!(legacy.sharing());
        assert_eq!(legacy.epoch().as_deref(), Some("legacy:abc:5"));
        assert_eq!(legacy.shown().epoch.as_deref(), Some("legacy:abc:5"));
    }

    #[test]
    fn a_broken_watch_is_cleared_and_unknown_fields_survive() {
        let saved = Saved::from_doc(
            json!({"sharing": false, "installId": "x", "watchReport": "FB-1", "watchStartedAt": 10, "watchUntil": 5, "futureField": 7})
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        assert_eq!(saved.text("watchReport"), None);
        assert_eq!(saved.number("futureField"), Some(7));
    }

    #[test]
    fn a_watch_ends_on_its_deadline_on_counted_time_or_when_the_clock_goes_back() {
        let saved = Saved::from_doc(
            json!({"sharing": true, "installId": "x", "watchReport": "FB-1", "watchStartedAt": 1_000, "watchUntil": 11_000, "sharingUntil": 11_000, "watchCountedMs": 0, "watchCheckedAt": 1_000})
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        assert_eq!(
            saved.check_watch(3_000, None),
            WatchCheck::Running {
                counted_ms: 2_000,
                left_ms: 8_000
            }
        );
        assert_eq!(
            saved.check_watch(11_000, None),
            WatchCheck::Ended(WatchEnd::Expired)
        );
        assert_eq!(
            saved.check_watch(500, None),
            WatchCheck::Ended(WatchEnd::Clock)
        );
        assert_eq!(
            saved.check_watch(900, Some(0)),
            WatchCheck::Ended(WatchEnd::Clock)
        );
        assert_eq!(
            saved.check_watch(2_000, Some(10_000)),
            WatchCheck::Ended(WatchEnd::Expired)
        );
    }

    #[test]
    fn turning_sharing_on_or_changing_the_id_starts_a_new_period() {
        let mut saved = Saved::from_doc(
            json!({"sharing": false, "installId": "a"})
                .as_object()
                .cloned()
                .unwrap_or_default(),
        );
        assert!(saved.apply(Map::from_iter([("decidedAt".to_owned(), json!(1))])));
        let first = saved.epoch();
        assert!(!saved.apply(Map::from_iter([("askDoneAt".to_owned(), json!(1))])));
        assert_eq!(saved.epoch(), first);
        assert!(saved.apply(Map::from_iter([("sharing".to_owned(), json!(true))])));
        assert_ne!(saved.epoch(), first);
        let written: Value = serde_json::from_slice(&saved.to_json()).unwrap_or(Value::Null);
        assert_eq!(written["version"], 2);
        assert_eq!(written["sharing"], true);
    }

    #[test]
    fn a_new_period_moves_the_crash_times_and_a_late_progress_save_never_moves_them_back() {
        let one = |field: &str, value: Value| Map::from_iter([(field.to_owned(), value)]);
        let doc = json!({"sharing": false, "installId": "a", "epoch": "e", "crashCursor": 1});
        let mut saved = Saved::from_doc(doc.as_object().cloned().unwrap_or_default());
        let times = |saved: &Saved| (saved.number(CRASH_CURSOR), saved.number(CRASHES_SINCE));
        saved.apply_at(one("askDoneAt", json!(1)), 10);
        assert_eq!(times(&saved), (Some(1), None));
        saved.apply_at(one("sharing", json!(true)), 20);
        assert_eq!(times(&saved), (Some(20), Some(20)));
        saved.apply_at(one(CRASH_CURSOR, json!(30)), 35);
        assert_eq!(times(&saved), (Some(30), Some(20)));
        saved.apply_at(one("sharing", json!(false)), 36);
        assert_eq!(times(&saved), (Some(30), Some(20)), "nothing new counts");
        saved.apply_at(one("sharing", json!(true)), 38);
        let reset = new_identity(&saved, "b", "session");
        saved.apply_at(reset, 40);
        assert!(saved.sharing());
        assert_eq!(times(&saved), (Some(40), Some(40)));
        for late in [json!(30), Value::Null] {
            saved.apply_at(one(CRASH_CURSOR, late), 50);
            assert_eq!(times(&saved), (Some(40), Some(40)));
        }
        saved.apply_at(crashes_count_from(35), 60);
        assert_eq!(
            times(&saved),
            (Some(40), Some(40)),
            "a first start from before"
        );
    }
}
