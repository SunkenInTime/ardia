use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::json::Fields;
use crate::model::Millis;
use crate::persistence::DataDir;
use crate::persistence::documents::{
    DocRead, load_onboarding, read_versioned, update_onboarding, write_versioned,
};

static RELEASE_NOTES_IO: Mutex<()> = Mutex::new(());

pub const CHECK_IN_AFTER_MS: Millis = 7 * 24 * 60 * 60 * 1000;
pub const POSTCARD_MS: Millis = 86_400 * 1000;
pub const RELEASE_NOTES_DOC: &str = "release-notes.json";
pub const RELEASE_NOTES_VERSION: u64 = 1;
pub const LEGACY_CRATE_VERSION: &str = "0.3.0";
pub const VERSION_SOURCE_FIELD: &str = "versionSource";
pub const APP_VERSION_SOURCE: &str = "app";
pub const TELEMETRY_DOC: &str = "telemetry.json";
pub const TELEMETRY_VERSION: u64 = 2;
pub const TRIAL_FIELD: &str = "defaultBrowserTrialStartedAt";
pub const CHECK_IN_DONE_FIELD: &str = "defaultBrowserCheckInDoneAt";

pub const CHECK_IN_TITLE: &str = "How are you liking Ardia?";
pub const CHECK_IN_ACTION: &str = "Leave us feedback";
pub const ASK_TITLE: &str = "Help fix Ardia?";
pub const ASK_BODY: &str =
    "Share anonymous crash reports and usage stats. No sites, searches or typing. Ever.";
pub const ASK_SHARE: &str = "Share";
pub const ASK_NOT_NOW: &str = "Not now";
pub const WHATS_SENT: &str = "What's Sent";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReleaseNoteItem {
    pub title: &'static str,
    pub body: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReleaseNotes {
    pub version: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub items: &'static [ReleaseNoteItem],
}

const fn item(title: &'static str, body: &'static str) -> ReleaseNoteItem {
    ReleaseNoteItem { title, body }
}

pub const RELEASE_NOTES: &[ReleaseNotes] = &[ReleaseNotes {
    version: "1.0",
    title: "Hello, Ardia",
    summary: "The first release: a calm, fast browser that keeps your tabs, your pages and your focus in one place.",
    items: &[
        item(
            "A command bar for everything",
            "Search, type an address or jump to an open tab from the New Tab page, or from any page with ⌘L.",
        ),
        item(
            "Split view",
            "Drag a tab onto the page to see two or three side by side, stacked or in columns.",
        ),
        item(
            "Tab groups and pinned tabs",
            "Group related tabs, pin the ones you live in, and let Clean Up Tabs tidy the rest.",
        ),
        item(
            "Picture in Picture that stays out of the way",
            "Stash a video at the edge of the screen; click its site name to jump back to the tab.",
        ),
        item(
            "Bring everything with you",
            "Import bookmarks, history, passwords and open tabs from Chrome, Safari, Arc and more.",
        ),
        item(
            "Profiles with their own colour",
            "Keep work and personal apart, each with its own theme on the New Tab page.",
        ),
    ],
}];

pub fn notes_for(version: &str) -> Option<&'static ReleaseNotes> {
    RELEASE_NOTES.iter().find(|n| n.version == version)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingNotes {
    pub version: String,
    pub since: Millis,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseNotesDoc {
    pub last_version: String,
    pub pending: Option<PendingNotes>,
    pub version_tracked: bool,
}

fn usable(read: DocRead) -> Option<Fields> {
    match read {
        DocRead::Usable { doc, .. } => Some(doc),
        _ => None,
    }
}

fn millis(value: Option<&Value>) -> Option<Millis> {
    value
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .map(|v| v as Millis)
}

pub fn release_notes_from(doc: &Fields) -> Option<ReleaseNotesDoc> {
    let last_version = doc.get("lastVersion")?.as_str()?.to_owned();
    let pending = doc.get("pending").and_then(|p| {
        Some(PendingNotes {
            version: p.get("version")?.as_str()?.to_owned(),
            since: millis(p.get("since"))?,
        })
    });
    let version_tracked =
        doc.get(VERSION_SOURCE_FIELD).and_then(Value::as_str) == Some(APP_VERSION_SOURCE);
    Some(ReleaseNotesDoc {
        last_version,
        pending,
        version_tracked,
    })
}

pub fn load_release_notes(dir: &DataDir) -> Option<ReleaseNotesDoc> {
    usable(read_versioned(
        dir,
        RELEASE_NOTES_DOC,
        "version",
        RELEASE_NOTES_VERSION,
    ))
    .and_then(|doc| release_notes_from(&doc))
}

pub fn save_release_notes(dir: &DataDir, doc: &ReleaseNotesDoc) -> bool {
    let _io = RELEASE_NOTES_IO.lock();
    write_release_notes(dir, doc)
}

fn write_release_notes(dir: &DataDir, doc: &ReleaseNotesDoc) -> bool {
    let pending = doc.pending.as_ref().map_or(
        Value::Null,
        |p| json!({ "version": p.version, "since": p.since }),
    );
    let body = if doc.version_tracked {
        json!({
            "lastVersion": doc.last_version,
            "pending": pending,
            VERSION_SOURCE_FIELD: APP_VERSION_SOURCE,
        })
    } else {
        json!({ "lastVersion": doc.last_version, "pending": pending })
    };
    write_versioned(
        dir,
        RELEASE_NOTES_DOC,
        "version",
        RELEASE_NOTES_VERSION,
        body,
    )
    .unwrap_or(false)
}

fn parse_release_version(raw: &str) -> Option<(Vec<u64>, Option<&str>)> {
    let trimmed = raw.trim();
    let (core, pre) = match trimmed.split_once('-') {
        Some((core, pre)) if !pre.is_empty() => (core, Some(pre)),
        Some(_) => return None,
        None => (trimmed, None),
    };
    let parts: Option<Vec<u64>> = core
        .split('.')
        .map(|part| {
            (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
                .then(|| part.parse::<u64>().ok())
                .flatten()
        })
        .collect();
    let parts = parts?;
    (parts.len() >= 2 && parts.len() <= 4).then_some((parts, pre))
}

pub fn compare_release_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    let (x, xp) = parse_release_version(a)?;
    let (y, yp) = parse_release_version(b)?;
    let len = x.len().max(y.len());
    for i in 0..len {
        let ord = x
            .get(i)
            .copied()
            .unwrap_or(0)
            .cmp(&y.get(i).copied().unwrap_or(0));
        if ord != Ordering::Equal {
            return Some(ord);
        }
    }
    match (xp, yp) {
        (None, None) => Some(Ordering::Equal),
        (None, Some(_)) => Some(Ordering::Greater),
        (Some(_), None) => Some(Ordering::Less),
        (Some(xp), Some(yp)) if xp == yp => Some(Ordering::Equal),
        (Some(xp), Some(yp)) => {
            let p: Vec<&str> = xp.split('.').collect();
            let q: Vec<&str> = yp.split('.').collect();
            for (m, n) in p.iter().zip(&q) {
                if m == n {
                    continue;
                }
                let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
                return Some(match (digits(m), digits(n)) {
                    (true, true) => m
                        .parse::<u64>()
                        .unwrap_or(0)
                        .cmp(&n.parse::<u64>().unwrap_or(0)),
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    (false, false) => m.cmp(n),
                });
            }
            Some(p.len().cmp(&q.len()))
        }
    }
}

fn version_updated(saved: &ReleaseNotesDoc, next: &str) -> bool {
    if !saved.version_tracked && saved.last_version == LEGACY_CRATE_VERSION {
        return true;
    }
    match compare_release_versions(next, &saved.last_version) {
        Some(order) => order.is_gt(),
        None => saved.last_version != next,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackedReleaseNotes {
    pub doc: ReleaseNotesDoc,
    pub updated: bool,
}

pub fn track_release_notes(
    saved: Option<ReleaseNotesDoc>,
    version: &str,
    has_saved_session: bool,
    now: Millis,
) -> TrackedReleaseNotes {
    let version = version.trim();
    if version.is_empty() {
        return TrackedReleaseNotes {
            doc: saved.unwrap_or_else(|| ReleaseNotesDoc {
                last_version: String::new(),
                pending: None,
                version_tracked: false,
            }),
            updated: false,
        };
    }
    let version_changed = saved.as_ref().is_some_and(|s| s.last_version != version);
    let updated = saved
        .as_ref()
        .map_or(has_saved_session, |s| version_updated(s, version));
    let mut pending = saved.and_then(|s| s.pending);
    if updated {
        pending = notes_for(version).map(|_| PendingNotes {
            version: version.to_owned(),
            since: now,
        });
    } else if version_changed {
        pending = None;
    }
    if pending
        .as_ref()
        .is_some_and(|p| now.saturating_sub(p.since) > POSTCARD_MS)
    {
        pending = None;
    }
    TrackedReleaseNotes {
        doc: ReleaseNotesDoc {
            last_version: version.to_owned(),
            pending,
            version_tracked: true,
        },
        updated,
    }
}

pub fn check_in_due(trial_started: Option<Millis>, done: Option<Millis>, now: Millis) -> bool {
    matches!((trial_started, done), (Some(start), None) if now.saturating_sub(start) >= CHECK_IN_AFTER_MS)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckIn {
    pub trial_started: Option<Millis>,
    pub done: Option<Millis>,
    pub onboarding_completed: bool,
}

pub fn load_check_in(dir: &DataDir) -> CheckIn {
    let Some(doc) = load_onboarding(dir) else {
        return CheckIn::default();
    };
    CheckIn {
        trial_started: millis(doc.extra.get(TRIAL_FIELD)),
        done: millis(doc.extra.get(CHECK_IN_DONE_FIELD)),
        onboarding_completed: doc.completed(),
    }
}

pub fn record_check_in_done(dir: &DataDir, now: Millis) -> bool {
    update_onboarding(dir, |doc| {
        doc.extra.insert(CHECK_IN_DONE_FIELD.to_owned(), json!(now));
    })
    .unwrap_or(false)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TelemetryChoice {
    pub sharing: bool,
    pub decided: bool,
    pub ask_done: bool,
}

pub fn telemetry_from(doc: &Fields) -> TelemetryChoice {
    TelemetryChoice {
        sharing: doc.get("sharing").and_then(Value::as_bool) == Some(true),
        decided: millis(doc.get("decidedAt")).is_some(),
        ask_done: millis(doc.get("askDoneAt")).is_some(),
    }
}

fn load_telemetry_doc(dir: &DataDir) -> Fields {
    usable(read_versioned(
        dir,
        TELEMETRY_DOC,
        "version",
        TELEMETRY_VERSION,
    ))
    .unwrap_or_default()
}

pub fn load_telemetry(dir: &DataDir) -> TelemetryChoice {
    telemetry_from(&load_telemetry_doc(dir))
}

pub fn sharing_patch(
    current: &Fields,
    on: bool,
    now: Millis,
    install_id: impl FnOnce() -> String,
    app_version: &str,
) -> Fields {
    let was = telemetry_from(current);
    let ask_done = millis(current.get("askDoneAt")).unwrap_or(now);
    let mut patch = Fields::new();
    patch.insert("decidedAt".into(), json!(now));
    patch.insert("askDoneAt".into(), json!(ask_done));
    if on == was.sharing {
        return patch;
    }
    patch.insert("sharing".into(), json!(on));
    patch.insert("epoch".into(), Value::Null);
    if on {
        let id = current
            .get("installId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map_or_else(install_id, str::to_owned);
        patch.insert("installId".into(), json!(id));
        patch.insert("crashCursor".into(), json!(now));
        patch.insert("crashesSince".into(), json!(now));
        patch.insert("lastVersion".into(), json!(app_version));
        patch.insert("settingsDay".into(), Value::Null);
        patch.insert("sessionOpen".into(), json!(true));
    } else {
        patch.insert("context".into(), Value::Null);
        for field in [
            "watchReport",
            "watchStartedAt",
            "watchUntil",
            "sharingUntil",
        ] {
            patch.insert(field.into(), Value::Null);
        }
    }
    patch
}

pub fn ask_dismissed_patch(now: Millis) -> Fields {
    let mut patch = Fields::new();
    patch.insert("askDoneAt".into(), json!(now));
    patch
}

pub fn apply_telemetry_patch(dir: &DataDir, patch: Fields) -> bool {
    let mut doc = load_telemetry_doc(dir);
    doc.shift_remove("version");
    for (key, value) in patch {
        doc.insert(key, value);
    }
    write_versioned(
        dir,
        TELEMETRY_DOC,
        "version",
        TELEMETRY_VERSION,
        Value::Object(doc),
    )
    .unwrap_or(false)
}

pub fn set_sharing(
    dir: &DataDir,
    on: bool,
    now: Millis,
    app_version: &str,
    install_id: impl FnOnce() -> String,
) -> bool {
    let current = load_telemetry_doc(dir);
    let patch = sharing_patch(&current, on, now, install_id, app_version);
    apply_telemetry_patch(dir, patch)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NtpExtras {
    pub check_in: bool,
    pub telemetry: TelemetryChoice,
    pub existing_user: bool,
    pub release_notes: Option<&'static ReleaseNotes>,
}

impl Default for NtpExtras {
    fn default() -> Self {
        NtpExtras {
            check_in: false,
            telemetry: TelemetryChoice {
                sharing: false,
                decided: true,
                ask_done: true,
            },
            existing_user: false,
            release_notes: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NtpExtrasChange {
    CheckInFeedback,
    CheckInDismissed,
    TelemetryShare,
    TelemetryNotNow,
    TelemetryAskDismissed,
    ReleaseNotesRetired,
}

impl NtpExtras {
    pub fn telemetry_ask_due(&self, incognito: bool, onboarding: bool) -> bool {
        !self.telemetry.decided
            && !self.telemetry.ask_done
            && self.existing_user
            && !incognito
            && !onboarding
            && !self.check_in
            && self.release_notes.is_none()
    }

    pub fn apply(&mut self, change: NtpExtrasChange) {
        match change {
            NtpExtrasChange::CheckInFeedback | NtpExtrasChange::CheckInDismissed => {
                self.check_in = false
            }
            NtpExtrasChange::TelemetryShare => {
                self.telemetry = TelemetryChoice {
                    sharing: true,
                    decided: true,
                    ask_done: true,
                }
            }
            NtpExtrasChange::TelemetryNotNow => {
                self.telemetry = TelemetryChoice {
                    sharing: false,
                    decided: true,
                    ask_done: true,
                }
            }
            NtpExtrasChange::TelemetryAskDismissed => self.telemetry.ask_done = true,
            NtpExtrasChange::ReleaseNotesRetired => self.release_notes = None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectedReleaseNotes {
    pub doc: ReleaseNotesDoc,
    pub updated: bool,
    pub needs_save: bool,
}

pub fn inspect_release_notes(
    dir: &DataDir,
    app_version: &str,
    has_saved_session: bool,
    now: Millis,
) -> InspectedReleaseNotes {
    let read = read_versioned(dir, RELEASE_NOTES_DOC, "version", RELEASE_NOTES_VERSION);
    if matches!(read, DocRead::Newer | DocRead::Unusable("unreadable")) {
        return InspectedReleaseNotes {
            doc: ReleaseNotesDoc {
                last_version: String::new(),
                pending: None,
                version_tracked: false,
            },
            updated: false,
            needs_save: false,
        };
    }
    let saved = usable(read).and_then(|doc| release_notes_from(&doc));
    let tracked = track_release_notes(saved.clone(), app_version, has_saved_session, now);
    let needs_save = !tracked.doc.last_version.is_empty() && saved.as_ref() != Some(&tracked.doc);
    InspectedReleaseNotes {
        doc: tracked.doc,
        updated: tracked.updated,
        needs_save,
    }
}

pub fn ntp_extras_with_release_notes(
    dir: &DataDir,
    release_notes: &ReleaseNotesDoc,
    now: Millis,
) -> NtpExtras {
    let check_in = load_check_in(dir);
    NtpExtras {
        check_in: check_in_due(check_in.trial_started, check_in.done, now),
        telemetry: load_telemetry(dir),
        existing_user: check_in.onboarding_completed,
        release_notes: release_notes
            .pending
            .as_ref()
            .and_then(|p| notes_for(&p.version)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectedNtpExtras {
    pub extras: NtpExtras,
    pub release_notes: InspectedReleaseNotes,
}

pub fn inspect_ntp_extras(
    dir: &DataDir,
    app_version: &str,
    has_saved_session: bool,
    now: Millis,
) -> InspectedNtpExtras {
    let release_notes = inspect_release_notes(dir, app_version, has_saved_session, now);
    let extras = ntp_extras_with_release_notes(dir, &release_notes.doc, now);
    InspectedNtpExtras {
        extras,
        release_notes,
    }
}

pub fn persist_change(
    dir: &DataDir,
    change: NtpExtrasChange,
    now: Millis,
    app_version: &str,
    install_id: impl FnOnce() -> String,
) {
    match change {
        NtpExtrasChange::CheckInFeedback | NtpExtrasChange::CheckInDismissed => {
            record_check_in_done(dir, now);
        }
        NtpExtrasChange::TelemetryShare => {
            set_sharing(dir, true, now, app_version, install_id);
        }
        NtpExtrasChange::TelemetryNotNow => {
            set_sharing(dir, false, now, app_version, install_id);
        }
        NtpExtrasChange::TelemetryAskDismissed => {
            apply_telemetry_patch(dir, ask_dismissed_patch(now));
        }
        NtpExtrasChange::ReleaseNotesRetired => {
            let _io = RELEASE_NOTES_IO.lock();
            if let Some(mut doc) = load_release_notes(dir) {
                doc.pending = None;
                write_release_notes(dir, &doc);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> (std::path::PathBuf, DataDir) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "ardia-ntp-extras-{}-{id}-{}",
            std::process::id(),
            crate::store::now_ms()
        ));
        std::fs::create_dir_all(&root).expect("dir");
        (root.clone(), DataDir::new(root))
    }

    #[test]
    fn the_check_in_waits_a_week_after_the_trial_and_stops_once_done() {
        assert!(!check_in_due(None, None, 10));
        assert!(!check_in_due(Some(0), None, CHECK_IN_AFTER_MS - 1));
        assert!(check_in_due(Some(0), None, CHECK_IN_AFTER_MS));
        assert!(!check_in_due(Some(0), Some(5), CHECK_IN_AFTER_MS * 2));
    }

    #[test]
    fn release_notes_are_pending_only_after_an_update_with_notes_and_expire_after_a_day() {
        let fresh = track_release_notes(None, "1.0", true, 100).doc;
        assert_eq!(
            fresh.pending.as_ref().map(|p| p.version.as_str()),
            Some("1.0")
        );
        let none = track_release_notes(None, "0.2.49", true, 100).doc;
        assert_eq!(none.pending, None);
        let first_launch = track_release_notes(None, "1.0", false, 100).doc;
        assert_eq!(first_launch.pending, None);
        let later =
            track_release_notes(Some(fresh.clone()), "1.0", true, 100 + POSTCARD_MS + 1).doc;
        assert_eq!(later.pending, None);
        let same_day = track_release_notes(Some(fresh), "1.0", true, 200).doc;
        assert!(same_day.pending.is_some());
    }

    #[test]
    fn the_ask_shows_only_for_undecided_existing_users_with_nothing_else_on_the_page() {
        let mut extras = NtpExtras {
            check_in: false,
            telemetry: TelemetryChoice::default(),
            existing_user: true,
            release_notes: None,
        };
        assert!(extras.telemetry_ask_due(false, false));
        assert!(!extras.telemetry_ask_due(true, false));
        extras.check_in = true;
        assert!(!extras.telemetry_ask_due(false, false));
        extras.check_in = false;
        extras.apply(NtpExtrasChange::TelemetryAskDismissed);
        assert!(!extras.telemetry_ask_due(false, false));
    }

    #[test]
    fn sharing_and_dismissals_persist_like_the_old_documents() {
        let (root, dir) = temp();
        std::fs::write(
            root.join(TELEMETRY_DOC),
            r#"{"sharing":false,"installId":"abc","crashCursor":1,"crashesSince":1,"epoch":"old","version":2}"#,
        )
        .expect("write");
        assert!(set_sharing(&dir, true, 50, "9.9", || "fresh".into()));
        let doc = load_telemetry_doc(&dir);
        assert_eq!(doc.get("installId").and_then(Value::as_str), Some("abc"));
        assert_eq!(doc.get("crashCursor"), Some(&json!(50)));
        assert_eq!(doc.get("crashesSince"), Some(&json!(50)));
        assert_eq!(doc.get("epoch"), Some(&Value::Null), "a new period");
        assert_eq!(
            load_telemetry(&dir),
            TelemetryChoice {
                sharing: true,
                decided: true,
                ask_done: true
            }
        );
        assert!(record_check_in_done(&dir, 70));
        assert_eq!(load_check_in(&dir).done, Some(70));
        let tracked = track_release_notes(None, "1.0", true, 5).doc;
        assert!(save_release_notes(&dir, &tracked));
        persist_change(
            &dir,
            NtpExtrasChange::ReleaseNotesRetired,
            6,
            "1.0",
            String::new,
        );
        assert_eq!(load_release_notes(&dir).and_then(|d| d.pending), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn track_release_notes_reports_updates_for_version_bumps_and_existing_sessions() {
        let bumped = track_release_notes(
            Some(ReleaseNotesDoc {
                last_version: "0.2.50-nightly.2".into(),
                pending: None,
                version_tracked: true,
            }),
            "0.2.50-nightly.3",
            true,
            100,
        );
        assert!(bumped.updated);
        assert!(bumped.doc.version_tracked);
        assert_eq!(bumped.doc.last_version, "0.2.50-nightly.3");

        let same = track_release_notes(Some(bumped.doc.clone()), "0.2.50-nightly.3", true, 200);
        assert!(!same.updated);
        assert_eq!(same.doc.last_version, "0.2.50-nightly.3");

        let downgrade =
            track_release_notes(Some(bumped.doc.clone()), "0.2.50-nightly.2", true, 250);
        assert!(!downgrade.updated);
        assert_eq!(downgrade.doc.last_version, "0.2.50-nightly.2");

        let re_upgrade = track_release_notes(Some(downgrade.doc), "0.2.50-nightly.3", true, 260);
        assert!(re_upgrade.updated);

        let stable_from_nightly = track_release_notes(
            Some(ReleaseNotesDoc {
                last_version: "0.2.50-nightly.10".into(),
                pending: None,
                version_tracked: true,
            }),
            "0.2.50",
            true,
            270,
        );
        assert!(stable_from_nightly.updated);

        let existing_missing = track_release_notes(None, "0.2.50-nightly.3", true, 100);
        assert!(existing_missing.updated);
        assert_eq!(existing_missing.doc.last_version, "0.2.50-nightly.3");

        let fresh_missing = track_release_notes(None, "0.2.50-nightly.3", false, 100);
        assert!(!fresh_missing.updated);
        assert_eq!(fresh_missing.doc.last_version, "0.2.50-nightly.3");

        let empty = track_release_notes(Some(bumped.doc), "  ", true, 300);
        assert!(!empty.updated);
        assert_eq!(empty.doc.last_version, "0.2.50-nightly.3");
    }

    #[test]
    fn legacy_crate_version_upgrades_both_to_nightly_and_real_0_3_0_once() {
        let (root, dir) = temp();
        assert!(save_release_notes(
            &dir,
            &ReleaseNotesDoc {
                last_version: LEGACY_CRATE_VERSION.into(),
                pending: None,
                version_tracked: false,
            },
        ));
        let to_real_030 = inspect_release_notes(&dir, "0.3.0", true, 100);
        assert!(to_real_030.updated && to_real_030.needs_save);
        assert!(save_release_notes(&dir, &to_real_030.doc));
        let saved = load_release_notes(&dir).expect("saved");
        assert_eq!(saved.last_version, "0.3.0");
        assert!(saved.version_tracked);
        let repeat_030 = inspect_release_notes(&dir, "0.3.0", true, 200);
        assert!(!repeat_030.updated && !repeat_030.needs_save);

        assert!(save_release_notes(
            &dir,
            &ReleaseNotesDoc {
                last_version: LEGACY_CRATE_VERSION.into(),
                pending: None,
                version_tracked: false,
            },
        ));
        let to_nightly = inspect_release_notes(&dir, "0.2.50-nightly.4", true, 300);
        assert!(to_nightly.updated && to_nightly.needs_save);
        assert!(save_release_notes(&dir, &to_nightly.doc));
        assert_eq!(
            load_release_notes(&dir).map(|doc| (doc.last_version, doc.version_tracked)),
            Some(("0.2.50-nightly.4".into(), true))
        );
        let repeat_nightly = inspect_release_notes(&dir, "0.2.50-nightly.4", true, 400);
        assert!(!repeat_nightly.updated && !repeat_nightly.needs_save);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_unreadable_release_notes_marker_defers_tracking_until_it_can_be_read() {
        let root = tempfile::tempdir().expect("temp dir");
        let dir = DataDir::new(root.path());
        let marker = root.path().join(RELEASE_NOTES_DOC);
        let hidden = root.path().join("hidden.json");
        let saved = track_release_notes(None, "0.2.50-nightly.2", false, 100).doc;
        assert!(save_release_notes(&dir, &saved));
        std::fs::rename(&marker, &hidden).expect("hide marker");
        std::fs::create_dir(&marker).expect("block reads");
        for has_session in [true, false] {
            let unreadable = inspect_release_notes(&dir, "1.0", has_session, 200);
            assert!(!unreadable.updated);
            assert!(!unreadable.needs_save);
            assert!(unreadable.doc.pending.is_none());
        }

        std::fs::remove_dir(&marker).expect("unblock reads");
        std::fs::rename(&hidden, &marker).expect("restore marker");
        let same = inspect_release_notes(&dir, "0.2.50-nightly.2", true, 300);
        assert!(!same.updated && !same.needs_save);
        let next = inspect_release_notes(&dir, "1.0", true, 300);
        assert!(next.updated && next.needs_save);
        assert!(next.doc.pending.is_some());
        assert!(save_release_notes(&dir, &next.doc));
        assert_eq!(load_release_notes(&dir), Some(next.doc));
    }

    #[test]
    fn missing_and_damaged_release_notes_markers_still_start_tracking() {
        let root = tempfile::tempdir().expect("temp dir");
        let dir = DataDir::new(root.path());
        for damaged in [false, true] {
            if damaged {
                std::fs::write(root.path().join(RELEASE_NOTES_DOC), b"{").expect("damage marker");
            }
            for has_session in [false, true] {
                let plan = inspect_release_notes(&dir, "1.0", has_session, 100);
                assert_eq!(plan.updated, has_session);
                assert!(plan.needs_save);
            }
        }
    }

    #[test]
    fn a_newer_marker_is_left_alone_and_an_unwritable_one_fails_to_save() {
        let (root, dir) = temp();
        std::fs::write(
            root.join(RELEASE_NOTES_DOC),
            r#"{"lastVersion":"0.2.50-nightly.2","pending":null,"version":99}"#,
        )
        .expect("newer doc");
        let newer = inspect_release_notes(&dir, "0.2.50-nightly.3", true, 100);
        assert!(!newer.updated && !newer.needs_save);
        assert!(!save_release_notes(&dir, &newer.doc));
        let raw = std::fs::read_to_string(root.join(RELEASE_NOTES_DOC)).expect("raw");
        assert!(raw.contains(r#""version":99"#));
        let _ = std::fs::remove_dir_all(root);

        let (root, dir) = temp();
        std::fs::create_dir(root.join(RELEASE_NOTES_DOC)).expect("blocking dir");
        let unwritable = inspect_release_notes(&dir, "0.2.50-nightly.3", true, 100);
        assert!(!save_release_notes(&dir, &unwritable.doc));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn extreme_timestamps_do_not_overflow_postcard_or_check_in_age() {
        let tracked = track_release_notes(
            Some(ReleaseNotesDoc {
                last_version: "1.0".into(),
                pending: Some(PendingNotes {
                    version: "1.0".into(),
                    since: i64::MIN,
                }),
                version_tracked: true,
            }),
            "1.0",
            true,
            100,
        );
        assert_eq!(tracked.doc.pending, None);
        assert!(check_in_due(Some(i64::MIN), None, 100));
        assert!(!check_in_due(Some(i64::MAX), None, 100));
    }

    #[test]
    fn downgrade_clears_newer_pending_postcard_while_same_version_preserves_it() {
        let pending_doc = ReleaseNotesDoc {
            last_version: "1.0".into(),
            pending: Some(PendingNotes {
                version: "1.0".into(),
                since: 1_000,
            }),
            version_tracked: true,
        };
        let same = track_release_notes(Some(pending_doc.clone()), "1.0", true, 2_000);
        assert!(!same.updated);
        assert_eq!(same.doc.pending, pending_doc.pending);

        let downgraded = track_release_notes(Some(pending_doc), "0.9.0", true, 2_000);
        assert!(!downgraded.updated);
        assert_eq!(downgraded.doc.last_version, "0.9.0");
        assert_eq!(downgraded.doc.pending, None);
    }

    #[test]
    fn retiring_the_postcard_never_restores_an_older_launch_marker() {
        let (root, dir) = temp();
        let older = ReleaseNotesDoc {
            last_version: "0.9.0".into(),
            pending: None,
            version_tracked: true,
        };
        let launched = ReleaseNotesDoc {
            last_version: "1.0.0".into(),
            pending: None,
            version_tracked: true,
        };
        for _ in 0..20 {
            assert!(save_release_notes(&dir, &older));
            let start = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    start.wait();
                    persist_change(
                        &dir,
                        NtpExtrasChange::ReleaseNotesRetired,
                        0,
                        "1.0.0",
                        String::new,
                    );
                });
                start.wait();
                assert!(save_release_notes(&dir, &launched));
            });
            assert_eq!(load_release_notes(&dir), Some(launched.clone()));
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
