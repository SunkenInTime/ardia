use std::sync::Arc;
use std::time::{Duration, Instant};

use ardia_engine::mock::MockCall;
use ardia_engine::{EngineEvent, GlobalCommand, MockBrowserEngine};
use ardia_state::persistence::session::LoadOptions;
use ardia_state::windows::WindowKind;
use ardia_state::{Action, BrowserStore, DataDir};

use crate::coordinator::tests::{
    download_questions, emit_overflow, quitting_app, system_quit_attempt, terminate_attempts,
};
use crate::coordinator::{AppCoordinator, CoordinatorConfig};

mod answers;

const GIVE_UP: Duration = Duration::from_secs(30);

fn answers(mock: &MockBrowserEngine) -> usize {
    mock.calls()
        .iter()
        .filter(|call| {
            matches!(
                call,
                MockCall::Global(GlobalCommand::AnswerTerminate { quit: true, .. })
            )
        })
        .count()
}

fn open_window(app: &AppCoordinator) {
    app.dispatch_action(Action::OpenWindow {
        kind: WindowKind::Main,
        profile: None,
        url: None,
        frame: None,
    })
    .unwrap();
}

struct StuckSave {
    app: Arc<AppCoordinator>,
    mock: Arc<MockBrowserEngine>,
    resume: std::sync::mpsc::Sender<()>,
    _dir: tempfile::TempDir,
}

fn terminate_requested(attempt: Option<&str>) -> EngineEvent {
    EngineEvent::MenuCommand {
        command: "terminateRequested".into(),
        arg: attempt.map(str::to_owned),
    }
}

fn system_quit_behind_a_stuck_save(attempt: Option<&str>) -> StuckSave {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = BrowserStore::open(DataDir::new(dir.path()), LoadOptions::default()).unwrap();
    let store = Arc::new(store);
    let mock = Arc::new(MockBrowserEngine::started());
    let app = AppCoordinator::new(store.clone(), mock.clone(), CoordinatorConfig::default());
    app.start();
    app.pump();
    assert!(store.flush(GIVE_UP));
    let (reached, resume) = ardia_state::persistence::pause_next_admitted_rename_in(dir.path());
    open_window(&app);
    store.flush_soon();
    reached.recv_timeout(GIVE_UP).unwrap();
    mock.emit(terminate_requested(attempt));
    app.pump();
    assert!(app.is_shutting_down());
    assert_eq!(answers(&mock), 0, "the main thread waited for the save");
    StuckSave {
        app,
        mock,
        resume,
        _dir: dir,
    }
}

impl StuckSave {
    fn finish_until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        self.resume.send(()).unwrap();
        let limit = Instant::now() + GIVE_UP;
        while !done(self) {
            assert!(Instant::now() < limit, "{what}");
            self.app.pump();
            std::thread::yield_now();
        }
        self.app.pump();
    }

    fn answered(&self) -> Vec<(bool, Option<String>)> {
        self.mock
            .calls()
            .iter()
            .filter_map(|call| match call {
                MockCall::Global(GlobalCommand::AnswerTerminate { quit, attempt }) => {
                    Some((*quit, attempt.clone()))
                }
                _ => None,
            })
            .collect()
    }
}

#[test]
fn a_system_quit_behind_a_stuck_save_leaves_the_main_thread_free_and_answers_once_saved() {
    let quit = system_quit_behind_a_stuck_save(None);
    let windows = quit.app.store.snapshot().windows.len();
    open_window(&quit.app);
    assert_eq!(quit.app.store.snapshot().windows.len(), windows + 1);
    assert_eq!(answers(&quit.mock), 0);
    quit.finish_until("the quit was never answered", |quit| {
        answers(&quit.mock) > 0
    });
    assert_eq!(answers(&quit.mock), 1);
}

#[test]
fn a_system_quit_stays_held_while_it_saves_and_a_second_request_waits_for_the_same_save() {
    let quit = system_quit_behind_a_stuck_save(Some("1"));
    assert!(
        quit.app.holds_system_quit(),
        "the engine ends a quit nobody holds"
    );
    let attempt = quit.app.quit_attempt.lock().unwrap().id;
    quit.app.quit_with_downloads_confirmed(attempt);
    assert!(quit.app.holds_system_quit() && quit.app.is_shutting_down());
    quit.mock.emit(terminate_requested(Some("2")));
    quit.app.pump();
    assert!(
        quit.answered().is_empty(),
        "a second request got its yes before the save was done"
    );
    assert!(quit.app.holds_system_quit());
    quit.finish_until("the quit was never answered", |quit| {
        !quit.answered().is_empty()
    });
    assert_eq!(quit.answered(), [(true, Some("2".into()))]);
    assert!(!quit.app.holds_system_quit());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    AsksAgain,
    Cancels,
    GivesUp,
    Reads,
    LosesEvents,
    Saves,
}

struct Agreed {
    app: Arc<AppCoordinator>,
    mock: Arc<MockBrowserEngine>,
    id: u64,
    requests_at_once: usize,
    newest: u64,
    open: Option<u64>,
    stands: bool,
    accepted: bool,
    saved: bool,
    asked: usize,
    answered: usize,
}

impl Agreed {
    fn to_quit_with_a_download() -> Self {
        Self::before_reading_repeats(0)
    }

    fn before_reading_repeats(unread: u64) -> Self {
        let (app, mock) = quitting_app();
        mock.emit(system_quit_attempt("terminateRequested", "1"));
        app.pump();
        assert_eq!(download_questions(&app), [(1, true)]);
        let id = app.quit_attempt.lock().unwrap().id;
        let newest = 1 + unread;
        for repeat in 2..=newest {
            let repeat = repeat.to_string();
            mock.emit(system_quit_attempt("terminateRequested", &repeat));
        }
        assert!(app.start_saving_for(id));
        Self {
            app,
            mock,
            id,
            requests_at_once: 1,
            newest,
            open: Some(newest),
            stands: true,
            accepted: false,
            saved: false,
            asked: 0,
            answered: 0,
        }
    }

    fn take(&mut self, step: Step, order: &[Step]) {
        match step {
            Step::AsksAgain => {
                for _ in 0..self.requests_at_once {
                    self.newest += 1;
                    let newest = self.newest.to_string();
                    self.mock
                        .emit(system_quit_attempt("terminateRequested", &newest));
                }
                self.open = Some(self.newest);
            }
            Step::Cancels => {
                self.open = None;
                self.stands = false;
                self.accepted = false;
                self.mock.emit(EngineEvent::QuitCancelled);
            }
            Step::GivesUp => {
                self.stands &= self.accepted || self.open.is_none();
                if let Some(open) = self.open.take() {
                    let open = open.to_string();
                    self.mock
                        .emit(system_quit_attempt("terminateUnanswered", &open));
                }
            }
            Step::Reads => {
                self.app.pump();
            }
            Step::LosesEvents => {
                drop(self.app.feed.take_counted());
                self.app.resync();
            }
            Step::Saves => {
                if !std::mem::replace(&mut self.saved, true) {
                    self.app.answer_saved_quit(self.id);
                }
            }
        }
        let asked = download_questions(&self.app).len();
        assert!(
            asked == 0 || !self.stands,
            "{order:?}: asked about downloads again although the person already said yes"
        );
        self.asked += asked;
        let answers = terminate_attempts(&self.mock);
        for answer in &answers[self.answered..] {
            let open = self.open.take().map(|open| open.to_string());
            assert_eq!(*answer, (true, open), "{order:?}: only the open request");
            assert!(self.stands, "{order:?}: a yes nobody gave for this request");
            self.accepted = true;
        }
        self.answered = answers.len();
    }

    fn ends(&self, order: &[Step]) {
        let holds = self.app.holds_system_quit();
        let state = (holds, self.app.is_shutting_down());
        if self.stands {
            assert_eq!(self.open, None, "{order:?}: a request never got its yes");
            assert_eq!(state, (false, true), "{order:?}");
        } else if self.open.is_some() {
            assert_eq!(state, (true, false), "{order:?}");
            assert!(self.asked > 0, "{order:?}: a new quit asks");
        } else {
            assert_eq!(state, (false, false), "{order:?}: the quit is over");
            assert!(self.app.quit_attempt.lock().is_none(), "{order:?}");
        }
    }
}

fn every_order_of(length: u32) -> impl Iterator<Item = Vec<Step>> {
    const STEPS: [Step; 6] = [
        Step::AsksAgain,
        Step::Cancels,
        Step::GivesUp,
        Step::Reads,
        Step::LosesEvents,
        Step::Saves,
    ];
    (0..STEPS.len().pow(length)).map(move |mut left| {
        (0..length)
            .map(|_| {
                let step = STEPS[left % STEPS.len()];
                left /= STEPS.len();
                step
            })
            .collect()
    })
}

fn keeps_the_yes_with_its_quit(order: Vec<Step>, requests_at_once: usize) {
    keeps_a_yes_given_before(0, order, requests_at_once);
}

fn keeps_a_yes_given_before(unread: u64, mut order: Vec<Step>, requests_at_once: usize) {
    order.extend([Step::Saves, Step::Reads, Step::Reads]);
    let mut quit = Agreed::before_reading_repeats(unread);
    quit.requests_at_once = requests_at_once;
    for step in &order {
        quit.take(*step, &order);
    }
    quit.ends(&order);
}

#[test]
fn every_order_of_repeats_endings_reads_losses_and_the_save_keeps_the_yes_with_its_quit() {
    let a_repeat_of_an_open_question_is_given_up = vec![
        Step::Cancels,
        Step::AsksAgain,
        Step::Reads,
        Step::AsksAgain,
        Step::GivesUp,
    ];
    for order in every_order_of(4).chain([a_repeat_of_an_open_question_is_given_up]) {
        keeps_the_yes_with_its_quit(order, 1);
    }
}

#[test]
fn a_yes_given_before_its_repeats_are_read_stays_with_its_quit_in_every_order() {
    for unread in [1, 100] {
        for order in every_order_of(3) {
            keeps_a_yes_given_before(unread, order, 1);
        }
    }
}

#[test]
fn a_hundred_unread_repeats_at_a_time_change_nothing_in_any_order() {
    for order in every_order_of(3) {
        keeps_the_yes_with_its_quit(order, 100);
    }
}

#[test]
fn a_hundred_repeats_before_the_save_ends_get_its_yes_and_a_new_quit_does_not() {
    let mut quit = Agreed::to_quit_with_a_download();
    quit.requests_at_once = 100;
    let order = [Step::AsksAgain, Step::Saves];
    for step in order {
        quit.take(step, &order);
    }
    quit.ends(&order);
    assert_eq!(terminate_attempts(&quit.mock), [(true, Some("101".into()))]);

    for ending in [Step::Cancels, Step::GivesUp] {
        let mut quit = Agreed::to_quit_with_a_download();
        quit.requests_at_once = 100;
        let order = [Step::AsksAgain, ending, Step::AsksAgain, Step::Saves];
        for step in order {
            quit.take(step, &order);
        }
        assert!(terminate_attempts(&quit.mock).is_empty(), "{ending:?}");
        quit.take(Step::Reads, &order);
        assert!(quit.asked > 0, "{ending:?}: the new quit asks");
    }
}

#[test]
fn a_second_request_among_too_many_events_still_gets_the_answer_of_the_save() {
    let mut quit = Agreed::to_quit_with_a_download();
    let order = [Step::AsksAgain, Step::Reads, Step::Saves];
    quit.take(order[0], &order);
    emit_overflow(&quit.mock, 6_000_000);
    quit.take(order[1], &order);
    quit.take(order[2], &order);
    quit.ends(&order);
    assert_eq!(terminate_attempts(&quit.mock), [(true, Some("2".into()))]);
}

#[test]
fn a_system_quit_cancelled_while_it_saves_leaves_the_shutdown_and_is_never_answered() {
    let quit = system_quit_behind_a_stuck_save(Some("1"));
    let attempt = quit.app.quit_attempt.lock().unwrap().id;
    quit.mock.emit(EngineEvent::QuitCancelled);
    quit.app.pump();
    assert!(!quit.app.is_shutting_down() && !quit.app.holds_system_quit());
    quit.app.answer_saved_quit(attempt);
    assert!(quit.answered().is_empty());
    assert!(!quit.app.is_shutting_down());
    quit.resume.send(()).unwrap();
}

#[test]
fn a_late_save_after_the_engine_committed_keeps_the_committed_quit() {
    let quit = system_quit_behind_a_stuck_save(Some("1"));
    let attempt = quit.app.quit_attempt.lock().unwrap().id;
    quit.app.engine_will_shut_down();
    quit.app.answer_saved_quit(attempt);
    assert!(quit.answered().is_empty());
    assert!(quit.app.is_shutting_down());
    assert_eq!(
        quit.app.quit_attempt.lock().map(|open| open.id),
        Some(attempt)
    );
    quit.resume.send(()).unwrap();
}

fn system_quit_while_a_file_is_refused(
    in_the_apps_folder: bool,
) -> (Arc<AppCoordinator>, Arc<MockBrowserEngine>, impl FnOnce()) {
    let own = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let owed = if in_the_apps_folder { &own } else { &other }
        .path()
        .join("owed.json");
    let refused = ardia_fs::durable::refuse_writes_to(&owed);
    ardia_fs::durable::save_later(
        owed.clone(),
        b"{}".to_vec(),
        ardia_fs::durable::Options::PLAIN,
    );
    let mock = Arc::new(MockBrowserEngine::started());
    let app = AppCoordinator::new(
        Arc::new(crate::test_fixtures::fresh_store(
            ardia_state::IdGen::with_launch("owed"),
        )),
        mock.clone(),
        CoordinatorConfig {
            data_dir: Some(own.path().to_owned()),
            scratch: true,
            ..CoordinatorConfig::default()
        },
    );
    app.start();
    app.pump();
    mock.emit(terminate_requested(None));
    app.pump();
    let let_it_save = move || {
        drop(refused);
        assert!(ardia_fs::durable::flush_path(&owed, GIVE_UP));
        drop((own, other));
    };
    (app, mock, let_it_save)
}

#[test]
fn a_system_quit_never_waits_for_a_file_outside_its_own_folder() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let (_app, mock, let_it_save) = system_quit_while_a_file_is_refused(false);
    let answered = answers(&mock);
    let_it_save();
    assert_eq!(answered, 1, "another folder's file held the answer back");
}

#[test]
fn a_system_quit_still_waits_for_a_file_in_its_own_folder() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let (app, mock, let_it_save) = system_quit_while_a_file_is_refused(true);
    let answered = answers_while_the_save_is_refused(&app, &mock);
    let_it_save();
    assert_eq!(
        answered, 0,
        "the quit was answered before its file was saved"
    );
    pump_until_answered(&app, &mock);
}

fn answers_while_the_save_is_refused(app: &AppCoordinator, mock: &MockBrowserEngine) -> usize {
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(1));
        app.pump();
    }
    answers(mock)
}

fn pump_until_answered(app: &AppCoordinator, mock: &MockBrowserEngine) {
    let limit = Instant::now() + GIVE_UP;
    while answers(mock) == 0 {
        assert!(Instant::now() < limit, "the quit was never answered");
        app.pump();
        std::thread::yield_now();
    }
}

#[test]
fn an_approval_still_waiting_to_be_saved_is_on_disk_before_a_system_quit_is_answered() {
    use ardia_state::automation_rules::{APPROVALS_DOC, Approvals, HOOKS_FILE};

    let _scope = crate::control_scope::ControlScope::isolated();
    let data = tempfile::tempdir().unwrap();
    let config = data.path().join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join(HOOKS_FILE),
        r#"{"hooks": [{"name": "Ask", "on": "tab.opening", "match": ["*://ask.test/*"], "run": ["/bin/cat"]}]}"#,
    )
    .unwrap();
    let mock = Arc::new(MockBrowserEngine::started());
    let app = AppCoordinator::new(
        Arc::new(crate::test_fixtures::fresh_store(
            ardia_state::IdGen::with_launch("approval"),
        )),
        mock.clone(),
        CoordinatorConfig {
            data_dir: Some(data.path().to_owned()),
            scratch: true,
            ..CoordinatorConfig::default()
        },
    );
    app.start();
    app.pump();
    let key = app.automation_rules_view().pending[0].key.clone();
    let approvals = data.path().join(APPROVALS_DOC);
    let refused = ardia_fs::durable::refuse_writes_to(&approvals);
    app.approve_rule(&key);
    mock.emit(terminate_requested(None));
    app.pump();
    let answered = answers_while_the_save_is_refused(&app, &mock);
    drop(refused);
    assert!(ardia_fs::durable::flush_path(&approvals, GIVE_UP));
    assert_eq!(
        answered, 0,
        "the quit was answered before the approval was saved"
    );
    pump_until_answered(&app, &mock);
    let saved = serde_json::from_slice(&std::fs::read(&approvals).unwrap()).unwrap();
    assert!(Approvals::from_value(&saved).is_approved(&key));
}

#[test]
fn a_session_that_may_end_saves_even_if_windows_asks_while_the_main_thread_holds_the_app_lock() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = BrowserStore::open(DataDir::new(dir.path()), LoadOptions::default()).unwrap();
    let store = Arc::new(store);
    let engine = Arc::new(MockBrowserEngine::started());
    let app = AppCoordinator::new(store.clone(), engine, CoordinatorConfig::default());
    app.start();
    app.pump();
    assert!(store.flush(GIVE_UP));
    open_window(&app);
    let windows = store.snapshot().windows.len();
    {
        let _held = app.bridge.lock();
        app.save_before_the_session_ends();
    }
    let (reopened, _) = BrowserStore::open(
        DataDir::new(copy_of_the_session(dir.path()).path()),
        LoadOptions::default(),
    )
    .unwrap();
    assert_eq!(reopened.snapshot().windows.len(), windows);
    open_window(&app);
    assert_eq!(store.snapshot().windows.len(), windows + 1);
    assert!(store.flush(GIVE_UP));
}

fn copy_of_the_session(from: &std::path::Path) -> tempfile::TempDir {
    let copy = tempfile::tempdir().unwrap();
    std::fs::copy(from.join("session.json"), copy.path().join("session.json")).unwrap();
    copy
}

#[test]
fn the_wait_when_the_session_may_end_counts_towards_the_wait_at_the_end() {
    use super::{SAVE_LIMIT, left_after};
    assert_eq!(left_after(Duration::ZERO), SAVE_LIMIT * 2);
    assert_eq!(left_after(SAVE_LIMIT), SAVE_LIMIT);
    assert_eq!(left_after(SAVE_LIMIT * 5), Duration::ZERO);
}

#[test]
fn a_cancelled_sign_out_gives_the_next_quit_its_whole_wait_back() {
    let quit = system_quit_behind_a_stuck_save(None);
    assert_eq!(*quit.app.waited_for_session_end.lock(), Duration::ZERO);
    quit.app.save_before_the_session_ends();
    assert!(*quit.app.waited_for_session_end.lock() >= super::SAVE_LIMIT);
    quit.app.session_goes_on();
    assert_eq!(*quit.app.waited_for_session_end.lock(), Duration::ZERO);
    quit.resume.send(()).unwrap();
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let limit = Instant::now() + GIVE_UP;
    while !done() {
        assert!(Instant::now() < limit, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_sign_out_takes_the_start_off_the_launch_guards_count_until_it_is_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let starts = dir.path().join("launch-starts.txt");
    let (store, _) = BrowserStore::open(DataDir::new(dir.path()), LoadOptions::default()).unwrap();
    let store = Arc::new(store);
    let config = CoordinatorConfig {
        data_dir: Some(dir.path().to_path_buf()),
        ..CoordinatorConfig::default()
    };
    let app = AppCoordinator::new(
        store.clone(),
        Arc::new(MockBrowserEngine::started()),
        config,
    );
    app.start();
    app.pump();
    assert!(store.flush(GIVE_UP));
    std::fs::write(&starts, "2\n").unwrap();
    app.save_before_the_session_ends();
    wait_until("the start still counts", || !starts.exists());
    app.session_goes_on();
    let counted = || std::fs::read_to_string(&starts).ok();
    wait_until("the count isn't back", || counted().is_some());
    assert_eq!(counted().unwrap(), "2\n");

    assert!(store.close_files_by(Instant::now() + GIVE_UP));
    app.sign_out.asked();
    super::tell_the_launch_guard(&app);
    assert_eq!(
        counted().unwrap(),
        "2\n",
        "a late worker wrote after the end"
    );
}

#[test]
fn pages_that_go_down_with_the_session_are_not_shown_as_crashed() {
    for ending in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) =
            BrowserStore::open(DataDir::new(dir.path()), LoadOptions::default()).unwrap();
        let mock = Arc::new(MockBrowserEngine::started());
        let app = AppCoordinator::new(Arc::new(store), mock, CoordinatorConfig::default());
        app.start();
        app.pump();
        let page = ardia_engine::EngineTabId::from_raw(4_711).unwrap();
        let tab = ardia_state::TabId::new("dies-with-the-session");
        app.bridge.lock().tabs.insert(tab.clone(), page);
        app.session_ending
            .store(ending, std::sync::atomic::Ordering::Release);
        app.note_page_overlay(&EngineEvent::RendererGone {
            tab: page,
            status: "killed".into(),
            code: 15,
        });
        let shown = app.bridge.lock().page_overlays.overlay(&tab).gone;
        assert_eq!(shown.is_some(), !ending);
    }
}
