use super::*;
use crate::cli::{self, CliOutcome, LaunchConfig};
use ardia_state::persistence::session::SESSION;

const SAVED: &str = include_str!("../../../ardia-state/tests/fixtures/session-v12.json");

fn launch_config(data_dir: &std::path::Path) -> LaunchConfig {
    let folder = data_dir.to_string_lossy().into_owned();
    let args = ["ardia", "--background", "--data-dir", &folder].map(std::ffi::OsString::from);
    match cli::parse(args, &|_| None) {
        CliOutcome::Run(config) => *config,
        CliOutcome::Exit { message, .. } => panic!("{message}"),
    }
}

fn guard_wrote(folder: &std::path::Path, unfinished: u32, set_aside: bool) {
    let facts = format!(
        "{{\"waitedForPreviousMs\":0,\"unfinishedStartsBefore\":{unfinished},\"restoreStateSetAside\":{set_aside},\"profileHeldByAnother\":false}}\n"
    );
    std::fs::write(folder.join(FACTS), facts).expect("the guard's facts");
}

#[test]
fn a_start_that_works_removes_the_record_of_a_failed_one() {
    use crate::launch_guard::{report_start_failure, start_failure_tests};
    assert_eq!(
        start_failure_tests::left_and_sent_after_a_start(report_start_failure),
        (false, 1)
    );
}

#[test]
fn a_launch_after_the_guard_acted_opens_the_session_it_moved() {
    let folder = tempfile::tempdir().expect("a folder");
    let aside = folder.path().join("Recovery").join("20261222-081500");
    std::fs::create_dir_all(&aside).expect("a recovery folder");
    std::fs::write(aside.join(SESSION), SAVED).expect("a session");
    let config = launch_config(folder.path());
    let tabs = |config: &LaunchConfig| {
        let (store, _, _) = crate::boot::open_store(config).expect("a store");
        let state = store.snapshot();
        state
            .tabs
            .values()
            .filter(|tab| !tab.url.is_empty())
            .count()
    };
    let usual = tempfile::tempdir().expect("a folder");
    std::fs::write(usual.path().join(SESSION), SAVED).expect("a session");
    let saved = tabs(&launch_config(usual.path()));
    assert!(saved > 20);
    assert_eq!(note(&DataDir::new(folder.path())), None);
    guard_wrote(folder.path(), 2, true);
    assert_eq!(tabs(&config), saved);
    guard_wrote(folder.path(), 1, false);
    assert_eq!(tabs(&config), saved);
    std::fs::remove_file(folder.path().join(SESSION)).expect("the guard moves it again");
    guard_wrote(folder.path(), 2, true);
    assert_eq!(tabs(&config), 0);
    assert_eq!(
        std::fs::read_to_string(aside.join(SESSION)).expect("the first copy"),
        SAVED
    );
}
