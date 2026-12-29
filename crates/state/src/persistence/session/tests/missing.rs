use super::*;
use crate::BrowserState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saved {
    No,
    Whole,
    InPart,
    Damaged,
}

use Saved::{Damaged, InPart, No, Whole};

fn page(name: &str) -> String {
    format!("https://{name}.test/")
}

fn session_of(name: &str, saved: Saved) -> Option<String> {
    let mut doc = whole(&[&page(name)]);
    doc["closedTabs"] = json!([{
        "id": "c1", "windowId": "w1", "index": 1, "closedAt": 3,
        "tab": {"url": page("closed"), "title": "Closed", "profileId": "default"}
    }]);
    doc["leftHistories"] = json!([{"profileId": "default", "key": "gone", "cleared": true}]);
    if saved == InPart {
        doc["tabs"].as_array_mut().unwrap().push(json!({"id": 5}));
    }
    match saved {
        No => None,
        Whole | InPart => Some(doc.to_string()),
        Damaged => Some("{\"version\": 12, \"tabs\": ".to_owned()),
    }
}

fn put(dir: &DataDir, name: &str, body: Option<String>) {
    if let Some(body) = body {
        dir.write_atomic(name, body.as_bytes()).unwrap();
    }
}

fn copy_of(name: &str, saved: Saved, days: i64) -> Option<String> {
    let at = NOW - days * BACKUP_EVERY_MS;
    session_of(name, saved).map(|session| format!("{{\"backupAt\":{at},\"session\":{session}}}"))
}

fn expected(
    session: Saved,
    recovery: Saved,
    newer: Saved,
    older: Saved,
    taken: bool,
) -> Option<&'static str> {
    if matches!(session, Whole | InPart) {
        return Some("session");
    }
    if recovery == Whole {
        return Some("recovery");
    }
    let missing = session == No;
    if missing && recovery == InPart {
        return Some("recovery");
    }
    let copies = [("newer", newer), ("older", older)];
    let first = |wanted: Saved| {
        let found = copies.iter().find(|(_, saved)| *saved == wanted);
        found.map(|(name, _)| *name)
    };
    if missing && taken {
        return None;
    }
    let in_part = (recovery == InPart).then_some("recovery");
    first(Whole).or(in_part).or_else(|| first(InPart))
}

#[test]
fn every_mix_of_files_opens_the_session_it_should() {
    let every = [No, Whole, InPart, Damaged];
    let (mut opened_a_copy, mut stayed_empty) = (0, 0);
    for index in 0..4_usize.pow(4) * 2 {
        let pick = |place: u32| every[index / 4_usize.pow(place) % 4];
        let (session, recovery, newer, older) = (pick(0), pick(1), pick(2), pick(3));
        let taken = index >= 4_usize.pow(4);
        let case = format!(
            "session {session:?}, recovery {recovery:?}, newer copy {newer:?}, older copy {older:?}, taken by the guard {taken}"
        );
        let folder = tempfile::tempdir().unwrap();
        let dir = DataDir::new(folder.path());
        put(&dir, SESSION, session_of("session", session));
        put(&dir, RECOVERY_SESSION, session_of("recovery", recovery));
        put(&dir, "session-backup-1.json", copy_of("older", older, 2));
        put(&dir, "session-backup-2.json", copy_of("newer", newer, 1));
        let options = LoadOptions {
            guard_took_session: taken,
            ..LoadOptions::default()
        };
        let loaded = load(&dir, options, NOW, |data| (data, 0));
        let expected = expected(session, recovery, newer, older, taken);
        let opened = loaded.value.tabs.values().next().map(|tab| tab.url.clone());
        assert_eq!(opened, expected.map(page), "{case}");
        assert_eq!(
            loaded.report.source == SessionSource::Fresh,
            expected.is_none(),
            "{case}"
        );
        let from_a_copy = matches!(expected, Some("newer" | "older"));
        let closed = usize::from(expected.is_some() && !(from_a_copy && session == No));
        assert_eq!(loaded.value.closed.tabs.len(), closed, "{case}");
        assert_eq!(
            loaded.value.closed.left_histories.len(),
            usize::from(expected.is_some()),
            "{case}: histories still to be deleted"
        );
        opened_a_copy += usize::from(from_a_copy && session == No);
        stayed_empty += usize::from(expected.is_none());
    }
    assert!(opened_a_copy > 0 && stayed_empty > 0);
}

#[test]
fn a_missing_session_passes_over_a_damaged_newest_copy() {
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    put(&dir, "session-backup-1.json", copy_of("kept", Whole, 4));
    put(&dir, "session-backup-2.json", copy_of("in-part", InPart, 3));
    put(
        &dir,
        "session-backup-3.json",
        copy_of("damaged", Damaged, 2),
    );
    let (data, report, _) = load_plain(&dir);
    assert_eq!(data.tabs[&TabId::new("t1")].url, page("kept"));
    let name = "session-backup-1.json".to_owned();
    assert_eq!(report.source, SessionSource::Backup { name, age_days: 4 });
    assert_eq!(report.dropped_rows, 0);
}

#[test]
fn a_session_opened_from_a_copy_lists_nothing_as_closed() {
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    let mut doc: Value =
        serde_json::from_str(include_str!("../../../../tests/fixtures/session-v12.json")).unwrap();
    let group =
        json!([{"id": "cg1", "group": {"id": "g1", "name": "Closed"}, "tabs": [], "closedAt": 3}]);
    doc["closedGroups"] = group.clone();
    doc["deletedGroups"] = group;
    let listed = |data: &SessionData| {
        let closed = &data.closed;
        [
            closed.tabs.len(),
            closed.windows.len(),
            closed.groups.len(),
            closed.deleted_groups.len(),
            closed.cleaned_tabs.len(),
        ]
    };
    put_backup(&dir, "session-backup-1.json", NOW - 1, &doc);
    let (data, _, _) = load_plain(&dir);
    assert_eq!(listed(&data), [0; 5]);
    assert!(!data.tabs.is_empty());

    put(&dir, SESSION, Some("{ cut".to_owned()));
    let (data, _, _) = load_plain(&dir);
    assert!(listed(&data).iter().all(|rows| *rows > 0));
}

#[test]
fn good_copies_outlast_eight_days_of_missing_sessions() {
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    for day in 1..=DAILY_BACKUPS_KEPT {
        let name = format!("{DAILY_BACKUP}{day}.json");
        let age = (DAILY_BACKUPS_KEPT - day + 1) as i64;
        put(&dir, &name, copy_of("kept", Whole, age));
    }
    for day in 0..=8 {
        let now = NOW + day * BACKUP_EVERY_MS;
        if dir.exists(SESSION) {
            dir.remove(SESSION).unwrap();
        }
        let mut loaded = load(&dir, LoadOptions::default(), now, |data| {
            BrowserState::hydrate(data, now)
        });
        assert!(matches!(loaded.report.source, SessionSource::Backup { .. }));
        loaded
            .files
            .save(&loaded.value.session_json(), now)
            .unwrap();
        let copies = backups(&dir, &[DAILY_BACKUP], now);
        if day == 0 {
            assert_eq!(copies.len(), DAILY_BACKUPS_KEPT + 1, "none goes at first");
        }
        assert!(copies.len() >= DAILY_BACKUPS_KEPT, "day {day}");
        for copy in copies {
            let tabs = copy.doc["tabs"].as_array().unwrap();
            assert_eq!(tabs.len(), 1, "day {day}: {}", copy.name);
            assert_eq!(tabs[0]["url"], page("kept"), "day {day}: {}", copy.name);
        }
    }
}

#[test]
fn a_copy_still_opens_fresh_windows_by_choice() {
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    let mut doc = whole(&[&page("kept")]);
    doc["settings"]["restoreSession"] = json!(false);
    put_backup(&dir, "session-backup-1.json", NOW - 1, &doc);
    let loaded = load(&dir, LoadOptions::default(), NOW, |data| {
        BrowserState::hydrate(data, NOW)
    });
    assert!(matches!(loaded.report.source, SessionSource::Backup { .. }));
    assert!(!loaded.value.settings.restore_session);
    assert!(loaded.value.windows.is_empty());
}
