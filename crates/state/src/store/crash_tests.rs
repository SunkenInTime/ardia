use super::*;
use crate::model::TabPin;
use crate::persistence::pin_guard::pin_census;
use crate::persistence::session::{SESSION, SessionData, SessionSource, older_build_document};
use crate::persistence::test_support::{
    Flush, Folder, PowerCut, Refused, crash_folders, folders_once_saved, read_folder, record, show,
};
use crate::windows::WindowKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

const NOW: Millis = 1_795_656_501_578;
const DAY: Millis = session::BACKUP_EVERY_MS;
const RECOVERY: &str = "session-recovery.json";

struct Opened {
    state: Arc<BrowserState>,
    files: SessionFiles,
    source: SessionSource,
    json: String,
    pins: BTreeSet<String>,
}

fn launch(root: &Path) -> Opened {
    let dir = DataDir::new(root);
    let loaded = session::load(&dir, LoadOptions::default(), NOW, |data| {
        BrowserState::hydrate(data, NOW)
    });
    let in_session = pin_census(&loaded.value).into_values().flatten();
    let backups = documents::load_pin_backups(&dir);
    let in_backups = backups
        .iter()
        .flat_map(|backup| backup.pins.values())
        .flat_map(|pins| {
            let tabs = pins.tabs.iter().map(|tab| format!("t:{}", tab.id));
            let groups = pins.groups.iter().map(|group| format!("g:{}", group.id));
            tabs.chain(groups)
        });
    Opened {
        pins: in_session.chain(in_backups).collect(),
        json: loaded.value.session_json(),
        source: loaded.report.source,
        state: Arc::new(loaded.value),
        files: loaded.files,
    }
}

fn with_window(state: &BrowserState, url: &str, launch: &str) -> (BrowserState, TabId) {
    let action = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: None,
        url: Some(url.into()),
        frame: None,
    };
    let (state, out) = state
        .reduce(action, NOW, &IdGen::with_launch(launch))
        .unwrap();
    let tab = state.windows[&out.window.unwrap()].tab_ids[0].clone();
    (state, tab)
}

fn with_pin(state: &BrowserState, tab: &TabId, pin: Option<TabPin>) -> BrowserState {
    let tab = tab.clone();
    let ids = IdGen::with_launch("pin");
    state
        .reduce(Action::SetPin { tab, pin }, NOW, &ids)
        .unwrap()
        .0
}

fn with_a_named_window(name: &str) -> (BrowserState, TabId) {
    let fresh = BrowserState::from_session(SessionData::fresh(LoadOptions::default()), NOW);
    with_window(&fresh, &format!("https://{name}.example/"), name)
}

fn saved_session(name: &str) -> String {
    let (state, tab) = with_a_named_window(name);
    with_pin(&state, &tab, Some(TabPin::TILE)).session_json()
}

fn saved_session_with_a_pinned_group(name: &str) -> String {
    let (state, tab) = with_a_named_window(name);
    let action = Action::GroupTabs {
        tabs: vec![tab],
        name: name.into(),
        pinned: true,
    };
    let ids = IdGen::with_launch("group");
    state.reduce(action, NOW, &ids).unwrap().0.session_json()
}

fn without_a_pin(state: &BrowserState) -> BrowserState {
    if let Some(tab) = state.tabs.values().find(|tab| tab.is_pinned()) {
        return with_pin(state, &tab.id, None);
    }
    let Some(group) = state.groups.values().find(|group| group.pinned) else {
        return state.clone();
    };
    let action = Action::UpdateGroup {
        group: group.id.clone(),
        patch: crate::GroupPatch {
            pinned: Some(false),
            ..Default::default()
        },
    };
    let ids = IdGen::with_launch("unpin");
    state.reduce(action, NOW, &ids).unwrap().0
}

fn pin_backup(session: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SESSION), session).unwrap();
    let before = launch(dir.path());
    assert!(!before.pins.is_empty());
    let after = Arc::new(without_a_pin(&before.state));
    PinGuard::new(Arc::clone(&before.state))
        .prepare(&DataDir::new(dir.path()), &after, NOW - DAY)
        .unwrap();
    std::fs::read_to_string(dir.path().join(documents::PINS_BACKUP)).unwrap()
}

fn edited(session: &str, edit: impl FnOnce(&mut Value)) -> String {
    let mut doc = serde_json::from_str(session).unwrap();
    edit(&mut doc);
    doc.to_string()
}

fn backup(days_old: i64, session: &str) -> String {
    let at = NOW - days_old * DAY;
    format!("{{\"backupAt\":{at},\"session\":{session}}}")
}

struct Start {
    name: &'static str,
    files: Folder,
    kept: Vec<String>,
}

fn starts() -> Vec<Start> {
    let whole = saved_session("old");
    let cut = |mark: &str| format!("{}{mark}", &whole[..whole.len() / 2]);
    let damaged = cut("cut in session.json");
    let damaged_older = cut("cut in the older build's document");
    let dropped = edited(&whole, |doc| {
        doc["tabs"].as_array_mut().unwrap().push(json!({"id": 5}));
    });
    let older = edited(&whole, |doc| doc["version"] = json!(9));
    let newer = edited(&whole, |doc| doc["version"] = json!(99));
    let days_ago = backup(2, &saved_session("days-ago"));
    let recovery = saved_session("recovered");
    let partial_recovery = edited(&recovery, |doc| {
        doc["tabs"].as_array_mut().unwrap().push(json!({"id": 5}));
    });
    let older_document = older_build_document();
    let older_document = older_document.as_str();
    let first_backup = "session-backup-1.json";
    let earlier_pins = pin_backup(&saved_session("earlier"));
    let earlier_group = pin_backup(&saved_session_with_a_pinned_group("earlier"));
    let grouped = saved_session_with_a_pinned_group("old");
    let start = |name, files: &[(&str, &str)], kept: &[&str]| Start {
        name,
        files: files
            .iter()
            .map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec()))
            .collect(),
        kept: kept.iter().map(|name| (*name).to_owned()).collect(),
    };
    let week: Vec<(String, String)> = (1..=7)
        .map(|n| (format!("session-backup-{n}.json"), backup(9 - n, &whole)))
        .collect();
    let mut full_week: Vec<(&str, &str)> = vec![(SESSION, whole.as_str())];
    full_week.extend(
        week.iter()
            .map(|(name, text)| (name.as_str(), text.as_str())),
    );
    vec![
        start("nothing saved yet", &[], &[]),
        start("whole", &[(SESSION, &whole)], &[]),
        start("whole, a backup to prune", &full_week, &[]),
        start(
            "whole, backed up today",
            &[(SESSION, &whole), (first_backup, &backup(0, &whole))],
            &[],
        ),
        start("damaged", &[(SESSION, &damaged)], &[SESSION]),
        start(
            "damaged, with a backup",
            &[(SESSION, &damaged), (first_backup, &days_ago)],
            &[SESSION],
        ),
        start(
            "damaged, with a recovery file",
            &[
                (SESSION, &damaged),
                (first_backup, &days_ago),
                (RECOVERY, &recovery),
            ],
            &[SESSION],
        ),
        start(
            "damaged, recovery file with a lost row",
            &[(SESSION, &damaged), (RECOVERY, &partial_recovery)],
            &[SESSION, RECOVERY],
        ),
        start("only a recovery file", &[(RECOVERY, &recovery)], &[]),
        start("only a backup", &[(first_backup, &days_ago)], &[]),
        start("only a week of backups", &full_week[1..], &[]),
        start(
            "whole, with a recovery file",
            &[(SESSION, &whole), (RECOVERY, &recovery)],
            &[RECOVERY],
        ),
        start("a row that can't load", &[(SESSION, &dropped)], &[SESSION]),
        start("older version", &[(SESSION, &older)], &[SESSION]),
        start(
            "newer build",
            &[(SESSION, &newer), (first_backup, &days_ago)],
            &[SESSION],
        ),
        start(
            "newer build, older document",
            &[(SESSION, &newer), (older_document, &whole)],
            &[SESSION],
        ),
        start(
            "newer build, damaged older document",
            &[(SESSION, &newer), (older_document, &damaged_older)],
            &[SESSION, older_document],
        ),
        start(
            "whole, with a pin backup",
            &[(SESSION, &whole), (documents::PINS_BACKUP, &earlier_pins)],
            &[],
        ),
        start("whole, with a pinned group", &[(SESSION, &grouped)], &[]),
        start(
            "whole, with a group in the pin backup",
            &[(SESSION, &whole), (documents::PINS_BACKUP, &earlier_group)],
            &[],
        ),
        start(
            "whole, damaged pin backup",
            &[(SESSION, &whole), (documents::PINS_BACKUP, "{ cut")],
            &[documents::PINS_BACKUP],
        ),
    ]
}

fn issue_13575_loses(start: &Start, name: &str, refused: Refused) -> bool {
    let session_is_whole = start.name == "whole, with a recovery file";
    let nothing_can_be_kept_aside =
        start.name == "damaged, recovery file with a lost row" && refused == Refused::KeepingAside;
    name == RECOVERY && (session_is_whole || nothing_can_be_kept_aside)
}

fn files_holding<'a>(folder: &'a Folder, original: &[u8]) -> Vec<&'a String> {
    let files = folder.iter().filter(|(name, _)| !name.starts_with('.'));
    files
        .filter(|(_, bytes)| memchr::memmem::find(bytes, original).is_some())
        .map(|(name, _)| name)
        .collect()
}

fn holds(folder: &Folder, original: &[u8]) -> bool {
    !files_holding(folder, original).is_empty()
}

fn every_crash_opens_a_whole_session(refused: Refused) {
    for flush in [Flush::Folder, Flush::OrderThenFolder, Flush::File] {
        every_crash_with(refused, flush);
    }
}

fn every_crash_with(refused: Refused, flush: Flush) {
    let mut checked = 0;
    let mut broken = Vec::new();
    for start in starts() {
        for name in &start.kept {
            let found = files_holding(&start.files, &start.files[name]);
            assert_eq!(found, [name], "{}: {name} is told apart", start.name);
        }
        let dir = tempfile::tempdir().unwrap();
        show(dir.path(), &mut Folder::new(), &start.files);
        let old = launch(dir.path());
        let unpinned = without_a_pin(&old.state);
        let next = Arc::new(with_window(&unpinned, "https://new.example/", "new").0);
        let mut files = old.files.clone();
        let mut guard = PinGuard::new(Arc::clone(&old.state));
        let dirty = Dirty {
            session: true,
            ..Dirty::default()
        };
        let data = files.dir().clone();
        let (saved, trace) = record(dir.path(), refused, flush, || {
            save_dirty(&data, &mut files, &mut guard, None, &next, dirty, NOW)
        });
        let mut shown = read_folder(dir.path());
        for name in &start.kept {
            assert_eq!(
                holds(&shown, &start.files[name]),
                !issue_13575_loses(&start, name, refused),
                "{}: {name} after the save, {refused:?}",
                start.name
            );
        }
        let new = launch(dir.path());
        let must_save = refused != Refused::KeepingAside;
        assert!(
            !must_save || !saved.failed.any(),
            "{}: {:?}",
            start.name,
            saved.error
        );
        let expected = if saved.failed.any() {
            old.json.clone()
        } else {
            next.session_json()
        };
        assert_eq!(new.json, expected, "{}: {:?}", start.name, new.source);
        assert_eq!(
            old.json.contains(".example/"),
            old.source != SessionSource::Fresh
        );
        for folder in folders_once_saved(&start.files, &trace, flush) {
            show(dir.path(), &mut shown, &folder);
            assert_eq!(
                launch(dir.path()).json,
                expected,
                "{}: a finished save survives a power cut, {refused:?}, {flush:?}",
                start.name
            );
        }
        for cut in [
            PowerCut::LosesAnyUnsyncedChange,
            PowerCut::LosesTheLatestChangesWithoutFolderSyncs,
        ] {
            for (when, folder) in crash_folders(&start.files, &trace, cut, flush) {
                show(dir.path(), &mut shown, &folder);
                let opened = launch(dir.path());
                let whole = opened.json == old.json || opened.json == new.json;
                let in_place = folder.contains_key(SESSION) || !start.files.contains_key(SESSION);
                let pins = opened.pins.is_superset(&old.pins);
                let kept = start
                    .kept
                    .iter()
                    .filter(|name| !issue_13575_loses(&start, name, refused))
                    .all(|name| holds(&folder, &start.files[name]));
                checked += 1;
                if !(whole && in_place && pins && kept) {
                    broken.push(format!(
                        "{}, {cut:?}, {when}: whole {whole}, session.json there {in_place}, pins {pins}, original kept {kept}, opened {:?}",
                        start.name, opened.source
                    ));
                }
            }
        }
    }
    println!("{refused:?}, {flush:?}: {checked} crash folders opened");
    let few: Vec<_> = broken.iter().take(12).collect();
    assert!(broken.is_empty(), "{} of {checked}: {few:#?}", broken.len());
}

#[test]
fn a_crash_at_any_save_step_opens_the_old_or_the_new_session() {
    every_crash_opens_a_whole_session(Refused::Nothing);
}

#[test]
fn a_crash_at_any_save_step_is_safe_without_hard_links() {
    every_crash_opens_a_whole_session(Refused::Links);
}

#[test]
fn a_crash_at_any_save_step_is_safe_when_backups_are_plain_copies() {
    every_crash_opens_a_whole_session(Refused::LinksAndNewNames);
}

#[test]
fn a_crash_at_any_save_step_is_safe_when_nothing_can_be_kept_aside() {
    every_crash_opens_a_whole_session(Refused::KeepingAside);
}
