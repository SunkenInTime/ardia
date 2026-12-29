use std::path::Path;
use std::time::Duration;

use super::*;
use zeroize::Zeroizing;

struct Plain;

impl Sealer for Plain {
    fn seal(&self, plain: &[u8], _: &str) -> std::io::Result<Vec<u8>> {
        Ok(plain.to_vec())
    }

    fn open(&self, sealed: &[u8], _: &str) -> Option<Zeroizing<Vec<u8>>> {
        Some(Zeroizing::new(sealed.to_vec()))
    }
}

fn write(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn earlier_app() -> tempfile::TempDir {
    earlier_app_in(&std::env::temp_dir())
}

fn earlier_app_in(parent: &Path) -> tempfile::TempDir {
    #[cfg(unix)]
    let parent = parent.canonicalize().unwrap();
    let local = tempfile::tempdir_in(parent).unwrap();
    let folder = local.path().join(WEBUI_FOLDER);
    write(&folder.join("session.json"), "{}");
    write(&folder.join("Chromium/Local State"), "{}");
    write(
        &folder.join("Chromium/Ardia default/History"),
        "web history",
    );
    local
}

fn history(local: &Path) -> Option<String> {
    std::fs::read_to_string(local.join("Ardia/User Data/Default/History")).ok()
}

#[cfg(unix)]
#[test]
fn the_fixture_resolves_a_linked_temp_folder_but_migration_still_refuses_it() {
    let root = tempfile::tempdir().unwrap();
    let link = root.path().join("tmp");
    std::fs::create_dir(root.path().join("real")).unwrap();
    std::os::unix::fs::symlink("real", &link).unwrap();
    let local = earlier_app_in(&link);
    let linked = link.join(local.path().file_name().unwrap());
    let report = bring_back(&linked, &Plain, |_| ()).unwrap();
    assert_eq!(report.outcome, Outcome::Refused);
    assert_eq!(report.failed_stage, Some(ChromiumStage::Layout));

    assert!(ready(local.path(), &Plain));
    assert_eq!(history(local.path()).as_deref(), Some("web history"));
}

#[test]
fn it_is_due_only_until_this_app_was_used_or_has_the_data() {
    let nothing = tempfile::tempdir().unwrap();
    assert!(!due(nothing.path()));
    let local = earlier_app();
    assert!(due(local.path()));
    write(&local.path().join("Ardia/session.json"), "{}");
    assert!(
        due(local.path()),
        "0.2.47 left a session here, and it is older"
    );
    write(
        &local.path().join("Ardia").join(crate::instance::LOCK_FILE),
        "",
    );
    assert!(
        !due(local.path()),
        "what somebody did here since is never replaced"
    );
    let kept = |name: &str, body: &str| write(&local.path().join("Ardia").join(name), body);
    let way = Direction::BackToApp;
    let progress = |installed: &[&str], aside: &[&str]| {
        serde_json::json!({ "installed": installed, "kept": aside }).to_string()
    };
    kept(way.progress(), &progress(&[], &[]));
    assert!(due(local.path()), "a stopped copy is finished");
    kept(way.attempt(), &format!(r#"{{"attempt":{TRIES}}}"#));
    for (left, again) in [
        (progress(&[], &[]), false),
        (progress(&["Default"], &[]), true),
        (progress(&[], &["User Data-1"]), true),
    ] {
        kept(way.progress(), &left);
        assert_eq!(due(local.path()), again, "after {TRIES} tries: {left}");
    }
    kept(way.progress(), r#"{"installed":[]}"#);
    assert!(!due(local.path()), "an older list with nothing aside");
    kept(
        way.progress(),
        r#"{"mode":"replace","local_state":true,"installed":[]}"#,
    );
    assert!(due(local.path()), "an older list with the new key written");
    kept(way.progress(), r#"{"installed":[]}"#);
    kept(
        &format!("{}/User Data-1/Default/History", way.kept_folder()),
        "older history",
    );
    assert!(due(local.path()), "an older list with a profile left aside");
    for missing in ["session.json", "Chromium/Local State"] {
        let local = earlier_app();
        std::fs::remove_file(local.path().join(WEBUI_FOLDER).join(missing)).unwrap();
        assert!(!due(local.path()), "{missing}");
    }
}

#[test]
fn a_failed_copy_is_tried_again_a_few_starts_and_then_left_alone() {
    let local = earlier_app();
    write(
        &local.path().join("Ardia").join(crate::instance::LOCK_FILE),
        "",
    );
    let attempt = local
        .path()
        .join("Ardia")
        .join(Direction::BackToApp.attempt());
    for (tried, again) in [
        (1, true),
        (TRIES - 1, true),
        (TRIES, false),
        (TRIES + 1, false),
    ] {
        write(&attempt, &format!(r#"{{"attempt":{tried}}}"#));
        assert_eq!(due(local.path()), again, "after {tried} tries");
    }
}

#[test]
fn the_profile_comes_back_once() {
    let local = earlier_app();
    let report = bring_back(local.path(), &Plain, |_| panic!("nothing to wait for")).unwrap();
    assert!(
        matches!(
            report.outcome,
            Outcome::Migrated | Outcome::MigratedWithSkips
        ),
        "{}",
        report.to_json()
    );
    assert_eq!(history(local.path()).as_deref(), Some("web history"));
    assert!(finished(&local.path().join("Ardia")));
    write(
        &local.path().join("Ardia/User Data/Default/History"),
        "browsed since",
    );
    assert!(bring_back(local.path(), &Plain, |_| ()).is_none());
    assert!(ready(local.path(), &Plain));
    assert_eq!(history(local.path()).as_deref(), Some("browsed since"));
}

#[test]
fn a_start_beside_a_running_copy_waits_and_never_goes_on_forever() {
    let local = earlier_app();
    let held = local.path().join("Ardia").join("rnw-migration.lock");
    write(&held, "");
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .open(&held)
        .unwrap();
    lock.lock().unwrap();
    let mut waited = Duration::ZERO;
    let report = bring_back(local.path(), &Plain, |time| waited += time).unwrap();
    assert_eq!(report.outcome, Outcome::Busy);
    assert_eq!(waited, WAIT_FOR_ANOTHER_COPY);
    assert_eq!(history(local.path()), None);
    let mut holder = Some(lock);
    let mut looks = 0;
    let report = bring_back(local.path(), &Plain, |_| {
        looks += 1;
        if looks == 3 {
            drop(holder.take());
        }
    });
    assert_eq!(
        history(local.path()).as_deref(),
        Some("web history"),
        "{:?}",
        report.map(|r| r.outcome)
    );
}

const WEB_KEY: &str = "RFBBUEkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQ==";
const OTHER_KEY: &str = "RFBBUEkHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBw==";

fn with_older_data(app_key: &str) -> tempfile::TempDir {
    let local = earlier_app();
    let state = |key| format!(r#"{{"os_crypt":{{"encrypted_key":"{key}"}}}}"#);
    let web = local.path().join(WEBUI_FOLDER).join("Chromium/Local State");
    write(&web, &state(WEB_KEY));
    let app = local.path().join(APP_FOLDER);
    write(&app.join("User Data/Local State"), &state(app_key));
    write(&app.join("User Data/Default/History"), "older history");
    write(&app.join(crate::instance::LOCK_FILE), "");
    local
}

#[test]
fn a_profile_left_aside_is_recovered_after_the_last_try_and_an_undone_one_is_left_alone() {
    for app_key in [WEB_KEY, OTHER_KEY] {
        let (mut left_aside, mut undone, mut only_unmarked, mut interrupted) = (0, 0, 0, 0);
        for (fail, undo_stops) in
            (1..20).flat_map(|at| [None, Some(1), Some(2), Some(3)].map(|undo| (at, undo)))
        {
            let local = with_older_data(app_key);
            let faults = Faults {
                fail_at_commit: Some(fail),
                crash_in_rollback_at: undo_stops,
                ..Faults::default()
            };
            let layout = Layout::back_to_app(local.path(), false);
            let report = ardia_shell_migration::return_chromium(&layout, &Plain, &faults);
            if finished(&local.path().join(APP_FOLDER)) {
                continue;
            }
            let attempt = Direction::BackToApp.attempt();
            write(
                &local.path().join(APP_FOLDER).join(attempt),
                &format!(r#"{{"attempt":{TRIES}}}"#),
            );
            let case = format!(
                "step {fail}, undo stops {undo_stops:?}: {}",
                report.to_json()
            );
            let live = local.path().join("Ardia/User Data/Default/History");
            match history(local.path()).as_deref() {
                None => {
                    left_aside += 1;
                    write(&live, "made by the next start");
                    assert!(due(local.path()), "{case}");
                    assert!(ready(local.path(), &Plain), "{case}");
                    assert_eq!(history(local.path()).as_deref(), Some("web history"));
                }
                Some("web history") if undo_stops.is_none() => {
                    only_unmarked += 1;
                    write(&live, "browsed since");
                    assert!(due(local.path()), "{case}");
                    assert!(ready(local.path(), &Plain), "{case}");
                    assert_eq!(history(local.path()).as_deref(), Some("browsed since"));
                }
                Some("older history") if undo_stops.is_none() => {
                    undone += 1;
                    assert!(!due(local.path()), "{case}");
                }
                found if due(local.path()) => {
                    interrupted += 1;
                    assert!(undo_stops.is_some(), "{case}: {found:?}");
                    assert!(ready(local.path(), &Plain), "{case}");
                    assert_eq!(history(local.path()).as_deref(), Some("web history"));
                }
                found => assert_eq!(found, Some("older history"), "{case}"),
            }
        }
        assert!(
            left_aside > 0 && undone > 0 && only_unmarked > 0 && interrupted > 0,
            "{left_aside} left aside, {undone} undone, {only_unmarked} only unmarked, {interrupted} interrupted"
        );
    }
}

#[test]
fn documents_stay_when_the_try_cannot_be_counted() {
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir(data.path().join(Direction::BackToApp.attempt())).unwrap();
    assert!(!tries_documents(data.path()));
}

fn normal_start(data_dir: &Path) -> crate::cli::LaunchConfig {
    let folder = data_dir.to_string_lossy().into_owned();
    let args = ["ardia", "--data-dir", &folder].map(std::ffi::OsString::from);
    let crate::cli::CliOutcome::Run(parsed) = crate::cli::parse(args, &|_| None) else {
        panic!("a normal start");
    };
    crate::cli::LaunchConfig {
        scratch: false,
        data_dir_from_env: false,
        kept_engine_dir: None,
        ..*parsed
    }
}

#[test]
fn documents_that_keep_failing_never_replace_later_work() {
    for (failures, comes) in [(TRIES - 1, true), (TRIES, false)] {
        let local = earlier_app();
        let earlier = local.path().join(WEBUI_FOLDER).join("session.json");
        let data_dir = local.path().join(APP_FOLDER);
        let config = normal_start(&data_dir);
        assert!(ready(local.path(), &Plain));
        write(&earlier, "unreadable");
        write(&data_dir.join("session.json"), "work since");
        for _ in 0..failures {
            crate::webui_import::import_for_start(&config).unwrap();
        }
        let session = crate::webui_import::tests::session(Some(11));
        write(&earlier, &session);
        crate::webui_import::import_for_start(&config).unwrap();
        let now = std::fs::read_to_string(data_dir.join("session.json")).unwrap();
        assert_eq!(now == session, comes, "after {failures} failures");
    }
}

#[test]
fn the_documents_follow_only_once_the_profile_is_there() {
    let local = earlier_app();
    let session = crate::webui_import::tests::session(Some(11));
    write(
        &local.path().join(WEBUI_FOLDER).join("session.json"),
        &session,
    );
    let data_dir = local.path().join(APP_FOLDER);
    write(&data_dir.join("session.json"), "from 0.2.47");
    let config = |scratch, data_dir_from_env| crate::cli::LaunchConfig {
        scratch,
        data_dir_from_env,
        ..normal_start(&data_dir)
    };
    let start = |config| {
        crate::webui_import::import_for_start(&config).unwrap();
        std::fs::read_to_string(data_dir.join("session.json")).unwrap()
    };
    assert_eq!(start(config(false, false)), "from 0.2.47");
    assert!(ready(local.path(), &Plain));
    assert_eq!(start(config(true, false)), "from 0.2.47", "a test folder");
    assert_eq!(start(config(false, true)), "from 0.2.47", "a named folder");
    assert_eq!(start(config(false, false)), session);
    write(&data_dir.join("session.json"), "used since");
    assert_eq!(start(config(false, false)), "used since");
}

fn hold_open(local: &Path) -> std::fs::File {
    let mut options = std::fs::File::options();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
    options
        .open(local.join(WEBUI_FOLDER).join("Chromium/lockfile"))
        .unwrap()
}

#[test]
fn a_start_beside_the_open_earlier_app_is_one_try() {
    let local = earlier_app();
    let attempt = || {
        let attempt = Direction::BackToApp.attempt();
        saved(&local.path().join(APP_FOLDER), attempt)["attempt"].as_u64()
    };
    let mut open = Some(hold_open(local.path()));
    for start in 1..=TRIES {
        assert!(due(local.path()), "start {start}");
        let mut waited = Duration::ZERO;
        let report = bring_back(local.path(), &Plain, |time| waited += time).unwrap();
        assert_eq!(report.failed_stage, Some(ChromiumStage::InUse));
        assert_eq!(waited, WAIT_FOR_A_CLOSING_APP, "start {start}");
        assert_eq!(attempt(), Some(start));
        let used = local
            .path()
            .join(APP_FOLDER)
            .join(crate::instance::LOCK_FILE);
        write(&used, "");
    }
    assert!(!due(local.path()), "it gives up after {TRIES} starts");
    let tried = local
        .path()
        .join(APP_FOLDER)
        .join(Direction::BackToApp.attempt());
    std::fs::remove_file(tried).unwrap();
    std::fs::remove_file(
        local
            .path()
            .join(APP_FOLDER)
            .join(crate::instance::LOCK_FILE),
    )
    .unwrap();
    let mut looks = 0;
    let report = bring_back(local.path(), &Plain, |_| {
        looks += 1;
        if looks == 3 {
            drop(open.take());
            std::fs::remove_file(local.path().join(WEBUI_FOLDER).join("Chromium/lockfile"))
                .unwrap();
        }
    });
    assert!(matches!(
        report.unwrap().outcome,
        Outcome::Migrated | Outcome::MigratedWithSkips
    ));
    assert_eq!(history(local.path()).as_deref(), Some("web history"));
}
