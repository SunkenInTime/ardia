use std::sync::mpsc::channel;
use std::time::Instant;

use super::*;
use crate::persistence::pause_next_admitted_rename_in;

const COPY: &str = "session-backup-1.json";

fn put_a_copy(dir: &DataDir) -> Vec<u8> {
    let at = now_ms() - 90_000_000;
    let copy = format!("{{\"backupAt\":{at},\"session\":{SAVED}}}").into_bytes();
    dir.write_atomic(COPY, &copy).unwrap();
    copy
}

fn from_a_copy(opened: &Opened) -> bool {
    matches!(&opened.report.source, SessionSource::Backup { name, .. } if name == COPY)
}

fn close(opened: &Opened) {
    assert!(
        opened
            .store
            .shutdown_by(Instant::now() + Duration::from_secs(20))
    );
}

fn crash(opened: &Opened) {
    assert!(opened.store.abandon_unsaved(Duration::from_secs(20)));
}

#[test]
fn a_start_from_a_copy_waits_until_the_copy_is_saved() {
    let (_folder, dir) = data_dir();
    put_a_copy(&dir);
    let (reached, resume) = pause_next_admitted_rename_in(dir.root());
    let (tell, started) = channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let opened = opened(&dir, SETTLED);
            tell.send(dir.exists(SESSION)).unwrap();
            crash(&opened);
        });
        reached.recv_timeout(Duration::from_secs(20)).unwrap();
        let early = started.recv_timeout(Duration::from_millis(300));
        resume.send(()).unwrap();
        assert!(early.is_err(), "the start didn't wait");
        assert!(started.recv_timeout(Duration::from_secs(20)).unwrap());
    });
}

#[test]
fn a_copy_opens_even_if_saving_it_gets_stuck() {
    let (_folder, dir) = data_dir();
    put_a_copy(&dir);
    let (reached, resume) = pause_next_admitted_rename_in(dir.root());
    let opened = opened(&dir, SETTLED);
    let stuck = reached.recv_timeout(Duration::from_secs(20)).is_ok();
    let saved_early = dir.exists(SESSION);
    drop(resume);
    assert!(stuck && !saved_early);
    assert!(from_a_copy(&opened));
    assert!(!opened.store.snapshot().tabs.is_empty());
    close(&opened);
    assert!(dir.exists(SESSION));
}

#[test]
fn a_copy_that_cant_be_saved_still_opens() {
    let (_folder, dir) = data_dir();
    put_a_copy(&dir);
    assert!(dir.fence().close(Duration::from_secs(1)));
    let opened = opened(&dir, SETTLED);
    assert!(from_a_copy(&opened));
    assert!(!opened.store.snapshot().tabs.is_empty());
    assert!(!dir.exists(SESSION));
}

#[test]
fn a_session_the_guard_set_aside_before_a_finished_start_doesnt_keep_a_copy_out() {
    let (_folder, dir) = data_dir();
    put_a_copy(&dir);
    put_aside(&dir, STAMP, SAVED.as_bytes());
    assert!(from_a_copy(&opened(&dir, SETTLED)));
}

#[test]
fn a_session_missing_after_a_crash_without_the_guard_taking_it_opens_a_copy() {
    for note in [UNFINISHED, JUST_SET_ASIDE] {
        let (_folder, dir) = data_dir();
        put_a_copy(&dir);
        let folder = dir.root().join(RECOVERY_FOLDER).join(STAMP);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("launch-look.json"), b"{}").unwrap();
        assert!(from_a_copy(&opened(&dir, note)), "{note:?}");
    }
}

#[test]
fn a_session_the_guard_took_again_stays_out_and_so_do_the_copies() {
    for clock_went_back in [false, true] {
        let (_folder, dir) = data_dir();
        let copy = put_a_copy(&dir);
        let first = put_aside(&dir, STAMP, SAVED.as_bytes());
        assert!(prepare(&dir, JUST_SET_ASIDE).unwrap());
        dir.remove(SESSION).unwrap();
        let second = put_aside(&dir, "20261222-081600", SAVED.as_bytes());
        if clock_went_back {
            let days_ago = SystemTime::now() - Duration::from_secs(3 * 86_400);
            clock::folder_made(first.parent().unwrap(), days_ago);
            clock::folder_made(second.parent().unwrap(), days_ago);
        }
        let empty = opened(&dir, JUST_SET_ASIDE);
        assert_eq!(
            empty.report.source,
            SessionSource::Fresh,
            "clock went back: {clock_went_back}"
        );
        assert!(empty.store.snapshot().tabs.is_empty());
        assert_eq!(fs::read(dir.root().join(COPY)).unwrap(), copy);
    }
}

fn put_an_old_session_aside(dir: &DataDir) {
    let old = put_aside(dir, "20261201-081500", br#"{"version":12,"tabs":[]}"#);
    let weeks_ago = SystemTime::now() - Duration::from_secs(21 * 86_400);
    clock::folder_made(old.parent().unwrap(), weeks_ago);
}

#[test]
fn a_session_set_aside_weeks_ago_doesnt_win_over_a_newer_copy() {
    for note in [UNFINISHED, JUST_SET_ASIDE] {
        let (_folder, dir) = data_dir();
        put_a_copy(&dir);
        put_an_old_session_aside(&dir);
        assert!(from_a_copy(&opened(&dir, note)), "{note:?}");
    }
}

#[test]
fn a_session_set_aside_after_the_newest_copy_still_comes_back() {
    let (_folder, dir) = data_dir();
    put_a_copy(&dir);
    put_an_old_session_aside(&dir);
    let latest = put_aside(&dir, STAMP, SAVED.as_bytes());
    let just_now = SystemTime::now() + Duration::from_secs(60);
    clock::folder_made(latest.parent().unwrap(), just_now);
    for note in [JUST_SET_ASIDE, UNFINISHED] {
        let dir = DataDir::new(dir.root());
        let rescued = opened(&dir, note);
        assert_eq!(rescued.report.source, SessionSource::Primary, "{note:?}");
        assert!(rescued.tabs_unloaded, "{note:?}");
        close(&rescued);
        fs::remove_file(dir.root().join(SESSION)).unwrap();
        fs::remove_file(dir.root().join(TRIED)).unwrap();
    }
}

fn session_on(page: &str) -> Value {
    let fresh = BrowserState::from_session(
        crate::persistence::session::SessionData::fresh(LoadOptions::default()),
        now_ms(),
    );
    let action = crate::actions::Action::OpenWindow {
        kind: crate::windows::WindowKind::Main,
        profile: None,
        url: Some(format!("https://{page}.example/")),
        frame: None,
    };
    let ids = crate::ids::IdGen::with_launch(page);
    let (state, _) = fresh.reduce(action, now_ms(), &ids).unwrap();
    serde_json::from_str(&state.session_json()).unwrap()
}

fn without_pages(mut session: Value) -> Value {
    for tab in session["tabs"].as_array_mut().unwrap() {
        tab["url"] = "".into();
    }
    session
}

fn in_part(mut session: Value) -> Value {
    session["tabs"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": 5}));
    session
}

fn put_copy(dir: &DataDir, number: usize, hours: i64, session: &str) {
    let at = now_ms() + hours * 3_600_000;
    let copy = format!("{{\"backupAt\":{at},\"session\":{session}}}");
    dir.write_atomic(&format!("{DAILY_BACKUP}{number}.json"), copy.as_bytes())
        .unwrap();
}

fn put_aside_hours_ago(dir: &DataDir, hours: u64) {
    let aside = put_aside(dir, STAMP, session_on("aside").to_string().as_bytes());
    let made = SystemTime::now() - Duration::from_secs(hours * 3_600);
    clock::folder_made(aside.parent().unwrap(), made);
}

#[test]
fn a_set_aside_session_newer_than_the_copy_that_would_open_comes_back() {
    let (_folder, dir) = data_dir();
    put_copy(&dir, 1, -30, &session_on("older").to_string());
    put_aside_hours_ago(&dir, 10);
    put_copy(&dir, 2, -5, &in_part(session_on("newer")).to_string());
    let opened = opened(&dir, UNFINISHED);
    assert_eq!(opened.report.source, SessionSource::Primary);
    let shown = addresses(&opened.store.snapshot());
    assert_eq!(shown, ["https://aside.example/"]);
}

#[test]
fn an_empty_copy_doesnt_keep_the_set_aside_session_out() {
    let (_folder, dir) = data_dir();
    put_copy(&dir, 1, -30, &session_on("older").to_string());
    put_aside_hours_ago(&dir, 10);
    let empty = without_pages(session_on("empty"));
    put_copy(&dir, 2, -5, &empty.to_string());
    let opened = opened(&dir, UNFINISHED);
    assert_eq!(opened.report.source, SessionSource::Primary);
    let shown = addresses(&opened.store.snapshot());
    assert_eq!(shown, ["https://aside.example/"]);
}

#[test]
fn a_page_lost_during_hydration_does_not_keep_the_set_aside_session_out() {
    let (_folder, dir) = data_dir();
    let empty = without_pages(session_on("empty"));
    put_copy(&dir, 1, -30, &empty.to_string());
    put_aside_hours_ago(&dir, 10);
    let mut lost = session_on("lost");
    lost["tabs"][0]["profileId"] = json!("gone");
    put_copy(&dir, 2, -5, &lost.to_string());
    let opened = opened(&dir, UNFINISHED);
    assert_eq!(opened.report.source, SessionSource::Primary);
    assert_eq!(
        addresses(&opened.store.snapshot()),
        ["https://aside.example/"]
    );
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Copied {
    No,
    Empty,
    Whole,
    InPart,
    Damaged,
}

#[test]
fn nothing_older_than_the_set_aside_session_opens_in_any_mix_of_two_copies() {
    use Copied::{Damaged, Empty, InPart, No, Whole};
    const ASIDE: i64 = -10;
    const HOURS: [i64; 5] = [-40, -30, -5, -1, 3];
    let pages = ["copy1", "copy2"].map(session_on);
    let mut seen = [0; 3];
    for index in 0..625 {
        let copy = |place: usize| {
            let pick = index / [1, 25][place] % 25;
            (
                HOURS[pick % 5],
                [No, Empty, Whole, InPart, Damaged][pick / 5],
            )
        };
        let copies = [copy(0), copy(1)];
        let (_folder, dir) = data_dir();
        for (place, (hours, copied)) in copies.into_iter().enumerate() {
            let session = match copied {
                No => continue,
                Empty => without_pages(pages[place].clone()).to_string(),
                Whole => pages[place].to_string(),
                InPart => in_part(pages[place].clone()).to_string(),
                Damaged => "{ cut".to_owned(),
            };
            put_copy(&dir, place + 1, hours, &session);
        }
        put_aside_hours_ago(&dir, ASIDE.unsigned_abs());
        let opened = opened(&dir, UNFINISHED);
        let shown = addresses(&opened.store.snapshot());
        let case = format!("{copies:?}: {shown:?}");
        let proves = |place: usize| {
            let (hours, copied) = copies[place];
            matches!(copied, Empty | Whole | InPart) && hours > ASIDE && hours <= 0
        };
        let first = |wanted: Copied| {
            let found = (0..2).filter(|place| copies[*place].1 == wanted);
            found.max_by_key(|place| (copies[*place].0, *place))
        };
        let chosen = [Whole, InPart, Empty].into_iter().find_map(first);
        let known_newer = chosen.filter(|place| match copies[*place].0 {
            hours if hours <= 0 => proves(*place),
            _ => *place == 1 && proves(0),
        });
        let expected = known_newer.map_or("aside", |place| ["copy1", "copy2"][place]);
        let opens_empty = known_newer.is_some_and(|place| copies[place].1 == Empty);
        let expected = (!opens_empty).then(|| format!("https://{expected}.example/"));
        assert_eq!(shown, Vec::from_iter(expected), "{case}");
        seen[known_newer.unwrap_or(2)] += 1;
    }
    assert!(seen.iter().all(|times| *times > 0), "{seen:?}");
}

#[test]
fn an_old_set_aside_session_comes_back_when_no_copy_can_be_used() {
    let (_folder, dir) = data_dir();
    dir.write_atomic(COPY, b"{ cut").unwrap();
    put_an_old_session_aside(&dir);
    let rescued = opened(&dir, UNFINISHED);
    assert_eq!(rescued.report.source, SessionSource::Primary);
}

#[test]
fn a_copy_dated_in_the_future_doesnt_hide_the_good_ones() {
    for note in [UNFINISHED, JUST_SET_ASIDE] {
        let (_folder, dir) = data_dir();
        put_a_copy(&dir);
        let in_an_hour = now_ms() + 3_600_000;
        let copy = format!("{{\"backupAt\":{in_an_hour},\"session\":{SAVED}}}");
        dir.write_atomic("session-backup-2.json", copy.as_bytes())
            .unwrap();
        put_an_old_session_aside(&dir);
        let opened = opened(&dir, note);
        let SessionSource::Backup { name, .. } = &opened.report.source else {
            panic!("{note:?}: {:?}", opened.report.source);
        };
        assert_eq!(name, "session-backup-2.json", "{note:?}: written last");
    }
}

#[test]
fn a_copy_dated_in_the_future_never_beats_what_the_guard_took() {
    let (_folder, dir) = data_dir();
    let in_an_hour = now_ms() + 3_600_000;
    let copy = format!("{{\"backupAt\":{in_an_hour},\"session\":{SAVED}}}");
    dir.write_atomic(COPY, copy.as_bytes()).unwrap();
    put_aside(&dir, STAMP, SAVED.as_bytes());
    let rescued = opened(&dir, JUST_SET_ASIDE);
    assert_eq!(rescued.report.source, SessionSource::Primary);
}

fn starts_until_one_is_empty(
    unfinished_before: u32,
    old_one_aside: bool,
    empty_copy: bool,
) -> Vec<SessionSource> {
    let (_folder, dir) = data_dir();
    put_a_copy(&dir);
    if empty_copy {
        let at = now_ms() - 3_600_000;
        let empty = format!(r#"{{"backupAt":{at},"session":{{"version":12,"tabs":[]}}}}"#);
        dir.write_atomic("session-backup-2.json", empty.as_bytes())
            .unwrap();
    }
    if old_one_aside {
        put_an_old_session_aside(&dir);
    }
    let mut unfinished = unfinished_before;
    let mut starts = Vec::new();
    for start in 0..12 {
        let dir = DataDir::new(dir.root());
        let recovers = unfinished >= 2;
        let set_aside = recovers && dir.exists(SESSION);
        if set_aside {
            let session = saved_session(&dir).unwrap();
            put_aside(&dir, &format!("20261222-0815{start:02}"), &session);
            dir.remove(SESSION).unwrap();
        }
        let note = GuardNote {
            set_aside,
            settled_before: unfinished == 0,
        };
        unfinished = if recovers { 1 } else { unfinished + 1 };
        let opened = opened(&dir, note);
        let empty = opened.store.snapshot().tabs.is_empty();
        starts.push(opened.report.source.clone());
        crash(&opened);
        if empty {
            break;
        }
        assert!(dir.exists(SESSION), "start {start} saved what it opened");
    }
    starts
}

#[test]
fn a_copy_is_saved_at_once_so_the_guard_can_end_a_crash_loop() {
    for case in 0..8 {
        let (old_one_aside, empty_copy) = (case & 1 > 0, case & 2 > 0);
        let (unfinished_before, expected) = if case & 4 > 0 { (1, 4) } else { (0, 5) };
        let starts = starts_until_one_is_empty(unfinished_before, old_one_aside, empty_copy);
        let case = format!(
            "{unfinished_before} before, old {old_one_aside}, empty {empty_copy}: {starts:?}"
        );
        assert!(
            matches!(&starts[0], SessionSource::Backup { name, .. } if name == COPY),
            "{case}"
        );
        assert_eq!(starts.last(), Some(&SessionSource::Fresh), "{case}");
        assert_eq!(starts.len(), expected, "{case}");
    }
}

#[test]
fn profiles_whose_folders_are_gone_stay_and_nothing_is_deleted_or_made() {
    let (folder, dir) = data_dir();
    put_a_copy(&dir);
    let folders = || {
        fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.path().is_dir())
            .count()
    };
    let listed = serde_json::from_str::<Value>(SAVED).unwrap()["profileOrder"].clone();
    let started = open(dir.clone(), LoadOptions::default(), None).unwrap();
    assert!(from_a_copy(&started));
    let state = started.store.snapshot();
    assert_eq!(json!(*state.profile_order), listed);
    assert_eq!(state.profiles.len(), listed.as_array().unwrap().len());
    assert!(state.persisted.data_to_delete.is_empty());
    assert!(state.persisted.orphaned_profile_data.is_empty());
    assert!(state.sync_retired().is_empty());
    close(&started);
    assert_eq!(folders(), 0);
    let saved: Value = serde_json::from_slice(&saved_session(&dir).unwrap()).unwrap();
    assert_eq!(saved["profileOrder"], listed);
}
